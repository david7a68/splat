//! The selected participant’s pinned controls and the separate dice bar.
use super::on_run;
use crate::encounter_run::dock::{Act, Amount, Press};
use crate::encounter_run::{Command, Panel, Run, view};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Styled,
    Window, div, prelude::*, px,
};
use kit::WithTooltip as _;
use theme::{Density, Type, TypeExt, colors};

pub(super) fn render(
    run: &Run,
    width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let narrow = width < px(404.0);
    // A button is blocked only while Amount is empty: words it cannot use stay, and its
    // press says why under them (`Run::use_amount`).
    let empty = run
        .amount
        .trim()
        .is_empty()
        .then_some("Type an amount first.");
    let amount = div()
        .key_context("RunAmount")
        .w(px(if narrow { 76.0 } else { 84.0 }))
        .flex_none()
        .on_key_down(super::keys::listener(cx, amount_keys))
        .child(
            kit::TextField::new(
                ("run-amount", run.id().as_u128() as u64),
                run.amount.clone(),
            )
            .placeholder("Amount")
            .name("Amount")
            .tight()
            .focus(run.focus_amount)
            .on_change(kit::on_edit(cx, |root, words: &str| {
                if let Some(run) = root.app.encounters.run_mut() {
                    // The words as typed: `dock::Amount::read` alone judges them.
                    run.edit_amount(words.to_owned());
                }
            })),
        );
    let parsed = Amount::read(&run.amount).ok();
    let act = |press| parsed.and_then(|amount| amount.act(press).ok().map(|(act, _)| act));
    let enter = act(Press::Enter);
    let save = run.save_caster().is_some();
    let label = if save { "Apply" } else { "Damage" };
    let damage = kit::Button::secondary("run-damage", label)
        .density(Density::Glance)
        .hint("Apply damage. Temporary HP absorbs it first.")
        .blocked(empty)
        .on_click(on_run(cx, move |run| run.use_amount(Press::Damage)));
    // Rolling damage fills Amount. Keep the adjacent actions still as Enter appears.
    let damage = damage.when(
        !narrow && (enter == Some(Act::Damage) || (save && enter.is_none())),
        |button| button.key_when("Enter", enter == Some(Act::Damage)),
    );
    let heal = kit::Button::secondary("run-heal", "Heal")
        .density(Density::Glance)
        .when(!narrow && enter == Some(Act::Heal), |button| {
            button.key("Enter")
        })
        .hint(if act(Press::ShiftEnter) == Some(Act::Heal) {
            "Heal (Shift+Enter)"
        } else {
            "Heal"
        })
        .blocked(empty)
        .on_click(on_run(cx, move |run| run.use_amount(Press::Heal)));
    let temp = kit::Button::secondary("run-temp-hp", "Temp HP")
        .density(Density::Glance)
        .name("Replace temporary HP")
        .hint("Replace temporary HP with this amount")
        .blocked(empty)
        .on_click(on_run(cx, move |run| run.use_amount(Press::TempHp)));
    let temp = if narrow {
        temp
    } else {
        temp.icon(icons::TEMP_HP)
    };
    let first = kit::h_flex()
        .gap(theme::XS)
        .child(amount)
        .child(damage)
        .child(
            div()
                .w(if narrow { theme::XS } else { theme::M })
                .flex_none(),
        )
        .child(heal)
        .child(temp)
        .flex_wrap();
    let second = if let Some(reason) = run.amount_refusal() {
        // A press that Amount's words refused says why, in place of line two, until those
        // words change.
        kit::h_flex()
            .min_h(px(28.0))
            .child(kit::target(
                kit::status(&kit::Status::new(
                    icons::WARN,
                    reason.to_owned(),
                    c.result.warning,
                )),
                reason.to_owned(),
            ))
            .into_any_element()
    } else if enter == Some(Act::SetHp) {
        kit::secondary_text("Enter sets current HP.").into_any_element()
    } else if let Some(damage) = run.hit_offer().map(|offer| offer.damage) {
        // An attack's total short of the AC left Amount empty: one press or I puts its damage
        // there. The page still gives no verdict.
        kit::h_flex()
            .gap(theme::S)
            .min_h(Density::Read.control())
            .child(
                kit::Button::secondary("run-hit-offer", format!("{damage} damage if it hits"))
                    .density(Density::Read)
                    .name(format!("If it hits: put {damage} damage in Amount"))
                    .hint("The total is below its AC. Put the damage in Amount if it hits.")
                    .key(if run.lookup_open { "" } else { "I" })
                    .on_click(on_run(cx, Run::take_hit_offer)),
            )
            .into_any_element()
    } else if !run.also.is_empty() {
        kit::h_flex()
            .min_h(px(28.0))
            .child(kit::text(
                Type::Small,
                c.muted,
                crate::encounter_run::dock::target_hint(),
            ))
            .into_any_element()
    } else if run
        .effect_open
        .as_ref()
        .is_some_and(|key| *key == run.state.participants[run.selected].key)
    {
        effect_line(run, cx).into_any_element()
    } else {
        selected_line(run, width, cx).into_any_element()
    };
    let index = run.selected;
    let p = &run.state.participants[index];
    let title = p.shown_name();
    let identity = crate::library::creature::stat_identity(&p.definition);
    let (presence, hint) = view::presence_action(p.present);
    let more = kit::MenuButton::new(
        "run-more-menu",
        kit::Button::quiet("run-more", "More")
            .icon_after(icons::DOWN)
            .density(Density::Read),
    )
    .item(kit::MenuItem::new("Correct").on_click(on_run(cx, |run| {
        run.panel = Panel::Record;
        run.close_lookup = true;
    })))
    .item(
        kit::MenuItem::new(presence)
            .detail(hint)
            .on_click(super::on_command(cx, Command::Presence(index, !p.present))),
    );
    let heading = kit::h_flex()
        .justify_between()
        .child(kit::target(
            div()
                .id("run-panel-title")
                .min_w_0()
                .flex_1()
                .truncate()
                .ty(Type::Title)
                .text_color(c.accent)
                .child(title.clone())
                .with_tooltip(title.clone()),
            format!("Selected: {title}"),
        ))
        .child(more);
    kit::v_flex()
        .flex_none()
        .w_full()
        .gap(theme::XS)
        .child(
            kit::v_flex()
                .py(theme::XS)
                .px(theme::S)
                .relative()
                .map(kit::selected_look)
                .child(heading)
                .when(!identity.is_empty(), |top| {
                    top.child(kit::text(Type::Small, c.muted, identity).italic())
                }),
        )
        .child(
            kit::h_flex()
                .gap(theme::S)
                .child(kit::text(Type::Strong, c.muted, "HP"))
                .child(super::roster::life(p, theme::RUN_REGULAR))
                .child(div().flex_1())
                .child(
                    kit::Button::quiet("run-edit", "Edit")
                        .name("Correct")
                        .density(Density::Read)
                        .on_click(on_run(cx, |run| {
                            run.panel = Panel::Record;
                            run.close_lookup = true;
                        })),
                ),
        )
        .child(first)
        .child(second)
}

/// Enter and Shift+Enter in Amount: damage and heal (Shift first, so a heal is never damage).
/// Beside Notes, a letter in Amount goes on to the note with the digits before it.
fn amount_keys(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(run) = root.app.encounters.run_mut() else {
        return;
    };
    let keys = &event.keystroke;
    if keys.key == "enter" && !keys.modifiers.control && !keys.modifiers.alt {
        run.enter(if keys.modifiers.shift {
            Press::ShiftEnter
        } else {
            Press::Enter
        });
        cx.stop_propagation();
        cx.notify();
        return;
    }
    if run.notes_open
        && let Some(typed) = keys
            .key_char
            .as_ref()
            .filter(|typed| typed.chars().any(|c| c.is_alphabetic()) && !keys.modifiers.control)
    {
        run.for_note = Some(format!("{}{typed}", std::mem::take(&mut run.amount)));
        run.return_focus = true;
        cx.stop_propagation();
        cx.notify();
    }
}

/// The dice field, Roll and the last roll's total (`dock::dice`).
pub(super) fn dice(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let roll = move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
        if let Some(run) = root.app.encounters.run_mut() {
            let expression = if run.dice.trim().is_empty() {
                "1d20".to_owned()
            } else {
                run.dice.trim().to_owned()
            };
            // Keep Enter in Dice for another roll, even if Amount still holds a number.
            if let Err(error) = run.roll_dice(&expression) {
                run.error = Some(error);
            }
        }
        cx.notify();
    };
    let result = run.dock_roll().map(|(total, line, name)| {
        kit::h_flex()
            .gap(theme::XS)
            .min_w_0()
            .flex_1()
            .child(kit::target(
                div()
                    .id("run-dice-result")
                    .min_w_0()
                    .flex_1()
                    .ty(Type::Small)
                    .text_color(c.muted)
                    .truncate()
                    .child(line.clone())
                    .with_tooltip(line),
                name,
            ))
            .when_else(
                run.copyable_roll() == Some(total),
                |row| {
                    row.child(
                        kit::Button::secondary("run-transfer", format!("Use {total}"))
                            .density(Density::Read)
                            .name(format!("Put {total} in Amount"))
                            .hint("Copy this total to Amount")
                            .on_click(on_run(cx, move |run| run.copy_roll(total))),
                    )
                },
                |row| row.child(kit::text(Type::Strong, c.text, format!("= {total}"))),
            )
    });
    let field = div().key_context("RunField").w(px(86.0)).flex_none().child(
        kit::TextField::new(("run-dice", run.id().as_u128() as u64), run.dice.clone())
            .placeholder("1d20")
            .name("Dice")
            .tight()
            .on_change(kit::on_edit(cx, |root, words: &str| {
                if let Some(run) = root.app.encounters.run_mut() {
                    run.dice = words.to_owned();
                }
            }))
            .on_enter(super::plain(cx, move |root, _, cx| roll(root, cx))),
    );
    let button = kit::Button::secondary("run-roll-dice", "Roll")
        .name("Roll dice")
        .density(Density::Read)
        .hint("Roll this expression. The result goes in the log.")
        .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| roll(root, cx)));
    kit::h_flex()
        .gap(theme::S)
        .flex_none()
        .py(theme::S)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(kit::secondary_text("Dice"))
        .child(field)
        .child(button)
        .children(result)
}

fn selected_line(run: &Run, width: gpui::Pixels, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let index = run.selected;
    let p = &run.state.participants[index];
    let conditions = kit::Button::quiet("run-dock-conditions", "Condition")
        .line_start()
        .density(Density::Read)
        .name("Conditions for this participant")
        .selected(run.panel == Panel::Conditions)
        .on_click(on_run(cx, |run| {
            if run.panel == Panel::Conditions {
                run.panel = Panel::Reference
            } else {
                run.open_conditions_tab()
            }
        }));
    let concentration = p.concentrates();
    let conc = toggle(
        "run-dock-conc",
        if width < px(380.0) {
            "Conc"
        } else {
            "Concentrating"
        },
        icons::CONCENTRATING,
        concentration,
        "Concentrating",
    )
    .hint("Mark concentration. It records your ruling only.")
    .on_click(super::on_command(
        cx,
        Command::Concentration(index, !concentration),
    ));
    let effect = kit::Button::quiet("run-dock-effect", "Effect")
        .icon(icons::PIN)
        .density(Density::Read)
        .name("Effect: words for this row")
        .hint("Pin words to this row, such as Bless 10 rounds")
        .on_click(on_run(cx, Run::open_effect_field));
    kit::h_flex()
        .justify_between()
        .flex_wrap()
        .child(conditions)
        .child(conc)
        .child(effect)
}

/// A quiet two-state action: its icon and word, filled while on (`view::toggle`).
fn toggle(
    id: &'static str,
    words: &'static str,
    icon: &'static str,
    on: bool,
    name: &'static str,
) -> kit::Button {
    kit::Button::quiet(id, words)
        .icon(icon)
        .density(Density::Read)
        .name(name)
        .selected(on)
}

/// Line two as one field while the DM adds an effect to the selected row (`dock::effect_line`):
/// Enter adds the words, Escape clears them; either puts the keyboard back in Amount.
fn effect_line(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let index = run.selected;
    let p = &run.state.participants[index];
    let key = p.key.clone();
    let words = run
        .effect_fields
        .get(&key)
        .map(|field| field.words.clone())
        .unwrap_or_default();
    let focus = run.effect_fields.get(&key).is_some_and(|field| field.focus);
    let hint = format!("Effect on {}, such as Bless 10 rounds", p.shown_name());
    let typing = key.clone();
    let entering = key.clone();
    let escaping = key.clone();
    div()
        .key_context("RunField")
        .flex()
        .flex_row()
        .items_center()
        .min_h(Density::Read.control())
        .on_key_down(super::keys::listener(
            cx,
            move |root: &mut SplatRoot, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                if let Some(run) = root.app.encounters.run_mut() {
                    if let Some(field) = run.effect_fields.get_mut(&escaping) {
                        field.clear();
                    }
                    run.effect_fields.retain(|_, field| !field.words.is_empty());
                    run.effect_open = None;
                    run.focus_amount = true;
                }
                cx.stop_propagation();
                cx.notify();
            },
        ))
        .child(
            kit::TextField::new(ElementId::Name(format!("run-effect-{key}").into()), words)
                .placeholder(hint.clone())
                .name("Effect")
                .focus(focus)
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        let field = run.effect_fields.entry(typing.clone()).or_default();
                        field.words = words.to_owned();
                        field.focus = false;
                    }
                }))
                .on_enter(super::plain(cx, move |root, _, cx| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.submit_effect(&entering);
                        run.effect_open = None;
                        run.focus_amount = true;
                    }
                    cx.notify();
                })),
        )
}
