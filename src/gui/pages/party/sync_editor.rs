//! The rows that change one sheet's combat values, for the values on the Party page and the run's
//! Edit tab.
use crate::gui::kit::{self, Button, Checkbox, Stepper, stepper};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};
use splat_party::combat_sync::editor::{Editor, Field, Step};
use splat_party::combat_sync::{CombatSync, READ_ONLY, SheetAction, UNSENT_SHEET_CHANGES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Host {
    Party(splat_party::party::SheetOwner),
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

    fn set(self, root: &mut SplatRoot, field: &Field, to: i64) {
        match self {
            Host::Party(owner) => root.app.party.set_value(owner, field, to),
            Host::Run(_) => self.with(root, |sync| sync.set(field, to)),
        }
    }

    /// The one way to a rest's form. A rest that a close kept comes back first, so no new form
    /// takes its place.
    pub(super) fn open_form(self, root: &mut SplatRoot, open: impl FnOnce(&mut CombatSync)) {
        root.app.recover_rests();
        self.with(root, open);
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

    fn check(
        self,
        part: impl std::fmt::Display,
        label: impl Into<gpui::SharedString>,
        on: bool,
    ) -> Checkbox {
        Checkbox::new(self.id(part), label, on)
    }

    /// A tick that is a value of the sheet.
    fn tick(
        self,
        field: Field,
        label: impl Into<gpui::SharedString>,
        on: bool,
        cx: &Context<SplatRoot>,
    ) -> Checkbox {
        let part = format!("{}-{}", field.key(), field.part());
        let press = kit::clicked(cx, move |root| self.set(root, &field, (!on).into()));
        self.check(part, label, on).on_click(press)
    }
}

pub(crate) fn stop_dialog(
    unfinished: &[String],
    title: &'static str,
    answer: impl Fn(&mut SplatRoot, bool) + Copy + 'static,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let help = "Splat keeps the changes and asks about them when sync starts again. A rest that has not gone is cancelled. One on its way may still finish: check that sheet before you try again.";
    kit::Dialog::new("stop-sync", title)
        .on_escape(kit::on_act(cx, move |root| answer(root, false)))
        .children(unfinished.iter().cloned().map(kit::body_text))
        .child(kit::help(help))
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

pub(crate) fn result(
    host: Host,
    sync: Option<&CombatSync>,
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

pub(super) fn state(sync: &CombatSync) -> kit::Status {
    let c = colors();
    if let Some(progress) = sync.progress() {
        kit::Status::new(icons::BUSY, progress, c.connection.busy)
    } else if let Some(seconds) = sync.retry_in() {
        let words = format!("Next read in {seconds} s");
        kit::Status::new(icons::REFRESH, words, c.result.warning)
    } else if sync.dirty() {
        kit::Status::new(icons::DRAFT, UNSENT_SHEET_CHANGES, c.document.unsaved)
    } else {
        kit::Status::new(icons::REFRESH, "Reads every 15 seconds", c.muted)
    }
}

/// The run's Edit tab. Its fight holds the HP, so the rows below the HP are the sheet's.
pub(crate) fn panel(
    index: usize,
    sync: Option<&CombatSync>,
    name: &str,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let host = Host::Run(index);
    let unstarted = CombatSync::default();
    let sync = sync.unwrap_or(&unstarted);
    let mut column = kit::v_flex().gap(XS);
    if !sync.enabled {
        let help = "Choose Start combat sync to read and update all linked sheets in this fight.";
        return column.child(kit::help(help)).into_any_element();
    }
    let refresh = Button::secondary(host.id("check-now"), "Refresh sheet")
        .density(Density::Read)
        .blocked(sync.busy().then_some("Wait for the current request."))
        .on_click(host.press(cx, CombatSync::check_now));
    column = column
        .child(kit::status(&kit::Status::of(
            &crate::encounter_run::view::sync_status(sync.state()),
        )))
        .child(
            kit::h_flex()
                .gap(S)
                .child(refresh)
                .child(kit::status(&state(sync)).whitespace_nowrap()),
        );
    let Some(editor) = sync.editor() else {
        let help = "If the first sheet read does not come, check the connection in Settings.";
        return column.child(kit::help(help)).into_any_element();
    };
    let form = form(host, sync, name, window, cx);
    column
        .children(limits(sync, &editor))
        .child(block_label("Rests and recovery"))
        .child(recovery(host, sync, cx))
        .children(form)
        .child(sections(host, sync, &editor, window, cx))
        .into_any_element()
}

/// What this sign-in or Splat cannot change on the sheet.
pub(super) fn limits(sync: &CombatSync, editor: &Editor) -> Vec<AnyElement> {
    let read_only = kit::Status::new(icons::READ_ONLY, READ_ONLY, colors().sync.read_only);
    let read_only = sync.read_only().then(|| kit::status(&read_only));
    let unread = editor.unread.clone();
    let unread = unread.map(|words| kit::Message::new(kit::Tone::Warning, words));
    let read_only = read_only.map(IntoElement::into_any_element).into_iter();
    read_only
        .chain(unread.map(IntoElement::into_any_element))
        .collect()
}

pub(crate) const USE_SHEET: &str = "Use D&D Beyond’s value";

pub(crate) fn conflicts(
    host: Host,
    sync: &CombatSync,
    name: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    conflicts_of(host, sync, name, |_| true, cx).into_any_element()
}

pub(super) fn conflicts_of(
    host: Host,
    sync: &CombatSync,
    name: &str,
    shown: impl Fn(&str) -> bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let in_party = matches!(host, Host::Party(_));
    let value = |label: &'static str, value: String| {
        let label = kit::secondary_text(label).w(px(80.)).flex_none();
        kit::flex_row()
            .items_baseline()
            .gap(L)
            .child(label)
            .child(kit::text(Type::Strong, c.text, value))
    };
    let mut block = kit::v_flex().gap(XS);
    let rows = sync.conflict_rows().into_iter();
    for row in rows.filter(|row| shown(&row.key)) {
        let title = if in_party {
            row.title.clone()
        } else {
            format!("{name} · {}", row.title)
        };
        let button = |part: &str, label: &'static str| {
            Button::secondary(host.id(format!("conflict-{part}-{}", row.key)), label)
                .name(format!("{name} · {} · {label}", row.title))
                .density(Density::Read)
        };
        let (used, kept) = (row.key.clone(), row.key.clone());
        block = block
            .child(kit::status(&kit::Status::new(
                icons::WARN,
                title,
                c.sync.conflict,
            )))
            .child(kit::text(Type::Small, c.text, row.message.clone()).max_w(READER_MEASURE))
            .child(value("Splat", row.splat.clone()))
            .child(value("D&D Beyond", row.beyond.clone()))
            .child(kit::button::line([
                button("use", USE_SHEET)
                    .blocked(row.busy)
                    .on_click(host.press(cx, move |sync| sync.use_remote(&used))),
                button("keep", row.keep)
                    .blocked(row.keep_blocked)
                    .on_click(host.press(cx, move |sync| sync.keep_local(&kept))),
            ]));
    }
    block
}

fn block_label(words: impl Into<gpui::SharedString>) -> Div {
    let words = kit::text(Type::Label, colors().muted, words);
    div().pt(L).pb(XS).child(words)
}

pub(super) fn row(label: &str, width: Pixels, value: impl IntoElement) -> Div {
    let label = kit::h_flex()
        .min_h(Density::Read.control())
        .w(width)
        .flex_none()
        .child(kit::secondary_text(label.to_owned()));
    kit::h_flex()
        .min_h(Density::Read.control())
        .child(label)
        .child(div().flex_1().min_w_0().child(value))
}

pub(super) const LABEL: Pixels = px(200.);

type Columns = (Pixels, Pixels);

pub(super) fn step_row(
    host: Host,
    sync: &CombatSync,
    step: &Step,
    (label, well): Columns,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    step_row_of(host, sync, step, (label, well), false, window, cx)
}

/// `first`: the layer that opens gives this number the keyboard.
pub(super) fn step_row_of(
    host: Host,
    sync: &CombatSync,
    step: &Step,
    (label, well): Columns,
    first: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let changed = Field::of(step);
    let digits = stepper::digits(step.value).max(3);
    let stepper = Stepper::new(
        host.id(format!("{}-{}", step.key, step.field)),
        step.name.clone(),
        step.value,
        step.range.clone(),
    )
    .well(well.max(stepper::well_for(window, digits)))
    .beside()
    .of(step.note.clone())
    .blocked(sync.edit_blocker(&step.key))
    .focus_selected(first)
    .amounts(matches!(host, Host::Party(_)) && *step.range.start() >= 0)
    .on_enter_or_leave(kit::on_edit(cx, move |root, value: &i64| {
        host.set(root, &changed, *value);
    }));
    let stepper = match host {
        Host::Party(_) => stepper.in_layer(),
        Host::Run(_) => stepper,
    };
    let note = step.note.clone().map(kit::help);
    let stepper = kit::h_flex().gap(S).child(stepper).children(note);
    row(&step.label, label, stepper)
}

/// The rows under the fight's own HP.
pub(crate) fn run_life(
    index: usize,
    sync: &CombatSync,
    columns: Columns,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<Div> {
    let editor = sync.editor()?;
    let host = Host::Run(index);
    let steps = editor.life.iter();
    let steps = steps.filter(|step| step.label != "Current HP");
    let steps = steps.map(|step| step_row(host, sync, step, columns, window, cx));
    let grid = kit::v_flex().gap(XS).children(steps.collect::<Vec<_>>());
    let blocked = sync.edit_blocker("inspiration");
    Some(grid.children(editor.inspiration.map(|on| {
        let tick = host.tick(Field::Inspiration, "Inspiration", on, cx);
        kit::h_flex().child(tick.blocked(blocked))
    })))
}

/// D&D Beyond applies each of these itself. Restore to life is for a character at 0 HP.
pub(super) fn recovery(
    host: Host,
    sync: &CombatSync,
    cx: &mut Context<SplatRoot>,
) -> gpui::AnyElement {
    let button = |part: &str, label: &'static str| {
        Button::secondary(host.id(part), label)
            .density(Density::Read)
            .blocked(sync.action_blocker())
    };
    let rest = |part, label, icon, long| {
        button(part, label)
            .icon(icon)
            .on_click(opens(cx, move |root| {
                host.open_form(root, |sync| sync.open_rest(long));
            }))
    };
    let mut buttons = vec![
        rest("short-rest", "Short rest…", icons::SHORT_REST, false),
        rest("long-rest", "Long rest…", icons::LONG_REST, true),
    ];
    if sync.at_zero_hp() {
        buttons.push(
            button("open-restore", "Restore to life…").on_click(opens(cx, move |root| {
                host.open_form(root, CombatSync::open_restore);
            })),
        );
    }
    kit::button::line(buttons).into_any_element()
}

/// A form takes the place of the layer that has its button.
fn opens(
    cx: &Context<SplatRoot>,
    open: impl Fn(&mut SplatRoot) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let open = kit::clicked(cx, open);
    move |event, window, cx| {
        kit::menu::close_open_popup(window, cx);
        open(event, window, cx);
    }
}

pub(super) fn form(
    host: Host,
    sync: &CombatSync,
    name: &str,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = sync.form.as_ref()?;
    let target = sync.record();
    let target = target.map_or(name, |sheet| &sheet.definition.splat_name);
    let blocker = sync.form_blocker();
    let mut fields = kit::v_flex().gap(XS);
    let mut question = format!("Send this rest for {target} to D&D Beyond? You cannot undo it.");
    let set = |form: SheetAction| host.press(cx, move |sync| sync.form = Some(form.clone()));
    let reset = |on| host.check("rest-reset", "Reset the maximum HP modifier to 0", on);
    let (title, take, note) = match form {
        SheetAction::RestoreLife { .. } => {
            question = format!("Restore {target} to life on D&D Beyond? You cannot undo it.");
            let note = "Choose how many HP to restore.";
            ("Restore to life?", "Restore full HP", note)
        }
        SheetAction::ShortRest {
            hit_dice,
            rejected,
            reset_max_hp_bonus,
        } => {
            fields = fields.child(kit::secondary_text("Hit Dice to spend"));
            for hit in sync.hit_dice() {
                let (class, left) = (hit.class, (hit.level - hit.used).max(0));
                let label = format!("{} (d{})", hit.name, hit.die);
                let spend = hit_dice.get(&class).copied().unwrap_or(0);
                let stepper = Stepper::new(
                    host.id(format!("rest-dice-{class}")),
                    label.clone(),
                    spend,
                    0..=left,
                )
                .well(stepper::well_for(window, 2))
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
                    row(&label, LABEL, value.child(stepper).child(left))
                        .items_start()
                        .min_h(Density::Read.control() + px(Type::Small.line())),
                );
            }
            fields = fields.child(reset(*reset_max_hp_bonus).on_click(set(
                SheetAction::ShortRest {
                    hit_dice: hit_dice.clone(),
                    rejected: rejected.clone(),
                    reset_max_hp_bonus: !reset_max_hp_bonus,
                },
            )));
            let note = if hit_dice.values().any(|spend| *spend > 0) {
                "This spends Hit Dice. Add the HP you gain in Current HP."
            } else {
                "This spends no Hit Dice."
            };
            ("Short rest", "Take short rest", note)
        }
        SheetAction::LongRest {
            reset_max_hp_bonus: hp,
            reduce_exhaustion: tired,
        } => {
            let long = |hp, tired| {
                set(SheetAction::LongRest {
                    reset_max_hp_bonus: hp,
                    reduce_exhaustion: tired,
                })
            };
            let label = "Reduce Exhaustion by one level";
            let exhaustion = host.check("rest-exhaustion", label, *tired);
            fields = fields
                .child(reset(*hp).on_click(long(!hp, *tired)))
                .child(exhaustion.on_click(long(*hp, !tired)));
            (
                "Long rest",
                "Take long rest",
                "D&D Beyond restores HP, hit dice, spell slots and resources by its own rules.",
            )
        }
    };
    let close = kit::on_act(cx, move |root| host.with(root, |sync| sync.form = None));
    let send = |part, label, all| {
        let button = Button::destructive(host.id(part), label)
            .no_return()
            .blocked(blocker);
        button.on_click(kit::clicked(cx, move |root| {
            let mut rested = false;
            host.with(root, |sync| {
                let restores = match &mut sync.form {
                    Some(SheetAction::RestoreLife { full }) => {
                        *full = all;
                        true
                    }
                    _ => false,
                };
                rested = sync.take_rest().is_ok() && !restores;
            });
            if let Host::Party(owner) = host
                && rested
            {
                root.app.sheet_rested(&owner.character.to_string());
            }
        }))
    };
    let dialog = kit::Dialog::new(host.id("recovery"), title)
        .on_escape(close)
        .child(fields)
        .child(kit::help(blocker.unwrap_or(note)))
        .children(blocker.is_none().then(|| kit::help(question)))
        .action(
            Button::secondary(host.id("cancel-rest"), "Cancel")
                .on_click(host.press(cx, |sync| sync.form = None)),
        );
    let dialog = match form {
        SheetAction::RestoreLife { .. } => {
            dialog.action(send("restore-one", "Restore 1 HP", false))
        }
        _ => dialog,
    };
    let dialog = dialog.action(send("take-rest", take, true));
    Some(dialog.present(window, cx))
}

const INVENTORY: &str = "section-inventory";

/// One width makes columns of them.
pub(super) fn condition_boxes(boxes: Vec<Checkbox>, window: &Window) -> Div {
    let widths = boxes.iter().map(|tick| tick.width(window));
    let width = widths.fold(Pixels::ZERO, Pixels::max).ceil();
    let boxes = boxes
        .into_iter()
        .map(|tick| div().w(width).flex_none().child(tick));
    kit::flex_row()
        .flex_wrap()
        .gap_x(L)
        .gap_y(XS)
        .children(boxes)
}

pub(super) fn conditions(
    host: Host,
    sync: &CombatSync,
    editor: &Editor,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<Div> {
    let blocked = sync.edit_blocker("conditions");
    let exhaustion = editor.exhaustion.as_ref();
    let boxes = editor.conditions.as_ref()?.iter().map(|(id, name, on)| {
        let label = splat_content::combat::condition_label(name, exhaustion.map(|step| step.value));
        let tick = host.tick(Field::Condition(*id, name), label, *on, cx);
        tick.name(*name).blocked(blocked)
    });
    let boxes = condition_boxes(boxes.collect(), window);
    let columns = (LABEL, Pixels::ZERO);
    let exhaustion = exhaustion.map(|step| step_row(host, sync, step, columns, window, cx));
    Some(kit::v_flex().gap(XS).child(boxes).children(exhaustion))
}

fn sections(
    host: Host,
    sync: &CombatSync,
    editor: &Editor,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let section =
        |part: &'static str, title: &str| kit::Section::new(host.id(part), title.to_owned(), false);
    let mut column = kit::v_flex().gap(XS).pt(S);
    if let Some(conditions) = conditions(host, sync, editor, window, cx) {
        let title = "Sheet conditions";
        column = column.child(section("section-conditions", title).child(conditions));
    }
    for part in &editor.sections {
        let named = part.things.iter().any(|(name, _)| !name.is_empty());
        let columns = (LABEL, Pixels::ZERO);
        let mut block = kit::v_flex().gap(XS);
        for (name, steps) in &part.things {
            let rows = steps
                .iter()
                .map(|step| step_row(host, sync, step, columns, window, cx));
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
        column = column.child(section(part.id, &part.title).child(block).children(help));
    }
    column
}
