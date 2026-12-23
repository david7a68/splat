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

    fn check(self, part: impl std::fmt::Display, label: &'static str, on: bool) -> Checkbox {
        Checkbox::new(self.id(part), label, on)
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

fn state(sync: &CombatSync) -> kit::Status {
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

pub(crate) fn panel(
    host: Host,
    sync: Option<&CombatSync>,
    name: &str,
    party: Option<(&super::State, LastRead)>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (party, read) = party.unzip();
    let unstarted = CombatSync::default();
    let sync = sync.unwrap_or(&unstarted);
    let mut column = kit::v_flex().gap(XS);
    if !sync.enabled {
        let Some(read) = read else {
            let help =
                "Choose Start combat sync to read and update all linked sheets in this fight.";
            return column.child(kit::help(help)).into_any_element();
        };
        let how = "Turn on Combat sync to change these values.";
        return column.child(read.view(how)).into_any_element();
    }
    let in_party = matches!(host, Host::Party(_));
    if !in_party {
        column = column.child(kit::status(&kit::Status::of(
            &crate::encounter_run::view::sync_status(sync.state()),
        )));
    }
    // On Party the header's Refresh reads this sheet too.
    let refresh = (!in_party).then(|| {
        Button::secondary(host.id("check-now"), "Refresh sheet")
            .density(Density::Read)
            .blocked(sync.busy().then_some("Wait for the current request."))
            .on_click(host.press(cx, CombatSync::check_now))
    });
    column = column.child(
        kit::h_flex()
            .gap(S)
            .children(refresh)
            .child(kit::status(&state(sync)).whitespace_nowrap()),
    );
    if in_party {
        column = column.child(conflicts(host, sync, name, cx));
    }
    let Some(editor) = sync.editor() else {
        let help = "If the first sheet read does not come, check the connection in Settings.";
        return column
            .child(read.map_or_else(|| kit::help(help), |read| read.view(help)))
            .into_any_element();
    };
    let read_only = kit::Status::new(icons::READ_ONLY, READ_ONLY, c.sync.read_only);
    let read_only = (sync.read_only()).then(|| kit::status(&read_only));
    column = column.children(read_only).children(
        editor
            .unread
            .clone()
            .map(|words| kit::Message::new(kit::Tone::Warning, words)),
    );
    if in_party {
        column = column
            .child(block_label("Hit points"))
            .child(life(host, sync, &editor, None, window, cx));
    }
    let form = form(host, sync, name, window, cx);
    column
        .child(block_label("Rests and recovery"))
        .child(recovery(host, sync, cx))
        .children(form)
        .child(sections(host, sync, &editor, party, window, cx))
        .into_any_element()
}

/// The values that the last read brought, where the DM cannot change them now.
pub(crate) struct LastRead {
    pub editor: Option<std::sync::Arc<Editor>>,
    pub age: String,
}

impl LastRead {
    fn view(&self, how: &str) -> Div {
        let words = kit::help(format!("Read {}. {how}", self.age));
        kit::v_flex().child(words).children(self.facts())
    }

    pub fn offline(&self, cx: &Context<SplatRoot>) -> AnyElement {
        let line = kit::wrapping_row()
            .gap_x(XS)
            .child(kit::help(format!("Read {}.", self.age)))
            .child(super::connect("party-sync-connect", cx).small())
            .child(kit::help("to change these values."));
        let column = kit::v_flex().child(line);
        column.children(self.facts()).into_any_element()
    }

    /// A zero says nothing, except where it counts what is left.
    fn facts(&self) -> Option<Div> {
        let editor = self.editor.as_ref()?;
        let fact = |label: &str, step: &Step| {
            let note = step.note.iter().map(|note| format!(" {note}"));
            let words = format!("{}{}", step.value, note.collect::<String>());
            let says = step.value != 0 || step.note.is_some();
            says.then(|| kit::fact::fact_line(label, [words]))
        };
        let group = |title: &str, facts: Vec<Div>| {
            let row = kit::wrapping_row().gap_x(L);
            let row = (!facts.is_empty()).then(|| row.children(facts));
            row.map(|row| {
                kit::v_flex()
                    .child(block_label(title.to_owned()))
                    .child(row)
            })
        };
        let life = editor.life.iter();
        let mut life: Vec<_> = life.filter_map(|step| fact(&step.label, step)).collect();
        let inspired = editor.inspiration == Some(true);
        life.extend(inspired.then(|| kit::fact::fact_line("Inspiration", ["Yes"])));
        let conditions = editor.conditions.iter().flatten();
        let conditions = conditions.filter(|(.., on)| *on).map(|(_, name, _)| {
            let level = editor.exhaustion.as_ref().filter(|_| *name == "Exhaustion");
            let level = level.map_or_else(String::new, |step| format!(" {}", step.value));
            kit::body_text(format!("{name}{level}"))
        });
        let sections = editor.sections.iter().map(|part| {
            // The Equipment tab has the items. Here are the ones that lose charges.
            let charges = part.id == INVENTORY;
            let title = if charges { "Item charges" } else { &part.title };
            let steps = part.things.iter().flat_map(|(name, steps)| {
                let steps = steps
                    .iter()
                    .filter(|step| !charges || step.field == "charges");
                steps.map(move |step| (if charges { name } else { &step.name }, step))
            });
            group(
                title,
                steps
                    .filter_map(|(label, step)| fact(label, step))
                    .collect(),
            )
        });
        let column = kit::v_flex().children(group("Hit points", life));
        let column = column.children(group("Sheet conditions", conditions.collect()));
        Some(column.children(sections.flatten()))
    }
}

pub(crate) const USE_SHEET: &str = "Use D&D Beyond’s value";

pub(crate) fn conflicts(
    host: Host,
    sync: &CombatSync,
    name: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
    for row in sync.conflict_rows() {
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
    block.into_any_element()
}

fn block_label(words: impl Into<gpui::SharedString>) -> Div {
    let words = kit::text(Type::Label, colors().muted, words);
    div().pt(L).pb(XS).child(words)
}

fn row(label: &str, width: Pixels, value: impl IntoElement) -> Div {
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

const LABEL: Pixels = px(200.);

type Columns = (Pixels, Pixels);

fn step_row(
    host: Host,
    sync: &CombatSync,
    step: &Step,
    (label, well): Columns,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let changed = step.clone();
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
    .on_enter_or_leave(kit::on_edit(cx, move |root, value: &i64| {
        host.with(root, |sync| sync.step(&changed, *value));
    }));
    let note = step.note.clone().map(kit::help);
    let stepper = kit::h_flex().gap(S).child(stepper).children(note);
    row(&step.label, label, stepper)
}

pub(crate) fn run_life(
    index: usize,
    sync: &CombatSync,
    columns: Columns,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<Div> {
    let editor = sync.editor()?;
    let host = Host::Run(index);
    Some(life(host, sync, &editor, Some(columns), window, cx))
}

fn life(
    host: Host,
    sync: &CombatSync,
    editor: &Editor,
    given: Option<Columns>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let steps = editor.life.iter().filter(|step| {
        given.is_none() || (step.key.as_str(), step.field) != ("hp", "removedHitPoints")
    });
    let columns = given.unwrap_or((LABEL, Pixels::ZERO));
    let mut grid = kit::v_flex().gap(XS);
    for step in steps {
        grid = grid.child(step_row(host, sync, step, columns, window, cx));
    }
    let blocked = sync.edit_blocker("inspiration");
    grid.children(editor.inspiration.map(|on| {
        kit::h_flex().child(
            host.check("inspiration", "Inspiration", on)
                .blocked(blocked)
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
            .on_click(kit::clicked(cx, move |root| {
                host.open_form(root, |sync| sync.open_rest(long));
            }))
    };
    let mut buttons = vec![
        rest("short-rest", "Short rest…", icons::SHORT_REST, false),
        rest("long-rest", "Long rest…", icons::LONG_REST, true),
    ];
    if sync.at_zero_hp() {
        buttons.push(
            button("open-restore", "Restore to life…").on_click(kit::clicked(cx, move |root| {
                host.open_form(root, CombatSync::open_restore);
            })),
        );
    }
    kit::button::line(buttons).into_any_element()
}

fn form(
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
        let button = Button::destructive(host.id(part), label).blocked(blocker);
        button.on_click(host.press(cx, move |sync| {
            if let Some(SheetAction::RestoreLife { full }) = &mut sync.form {
                *full = all;
            }
            let _ = sync.take_rest();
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

const COINS: &str = "section-currency";
const INVENTORY: &str = "section-inventory";

pub(super) fn personal(cx: &Context<SplatRoot>) -> Div {
    let link = Link::new("party-personal", "Sheet coins and items").small();
    let link = link.on_click(kit::clicked(cx, |root| {
        let state = &mut root.pages.party;
        state.page = super::sheet::SYNC_PAGE;
        state.open.extend([COINS, INVENTORY].map(str::to_owned));
        state.reveal.set(Some(COINS.to_owned()));
    }));
    kit::h_flex().child(link)
}

fn sections(
    host: Host,
    sync: &CombatSync,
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
    let mut column = kit::v_flex().gap(XS).pt(S);
    if let Some(present) = &editor.conditions {
        let blocked = sync.edit_blocker("conditions");
        let boxes = present.iter().map(|(id, name, on)| {
            let (id, on) = (*id, *on);
            host.check(format!("condition-{id}"), name, on)
                .blocked(blocked)
                .on_click(host.press(cx, move |sync| sync.set_condition(id, !on)))
        });
        let boxes = kit::flex_row()
            .flex_wrap()
            .gap_x(L)
            .gap_y(XS)
            .children(boxes);
        let columns = (LABEL, Pixels::ZERO);
        let exhaustion = editor.exhaustion.as_ref();
        let exhaustion = exhaustion.map(|step| step_row(host, sync, step, columns, window, cx));
        column = column.child(
            section("section-conditions", "Sheet conditions", cx)
                .child(boxes)
                .children(exhaustion),
        );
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
        column = column.child(
            section(part.id, &part.title, cx)
                .child(block)
                .children(help),
        );
    }
    column
}
