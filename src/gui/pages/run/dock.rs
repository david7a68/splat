//! The selected participant’s pinned controls and the separate dice bar.
use super::on_run;
use crate::encounter_run::dock::{Act, Amount, Press};
use crate::encounter_run::{Command, FocusTarget, Panel, RowFocus, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Styled,
    Window, div, prelude::*, px,
};
use kit::WithTooltip as _;
use theme::{Density, Type, TypeExt, colors};

pub(super) fn render(
    run: &Run,
    panel: Panel,
    width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let index = run.page.selected();
    let p = &run.state().participants[index];
    let title = p.shown_name();
    let narrow = width < px(404.0) || run.page.hide_panel();
    let keys = !run.page.lookup_open();
    // A button is blocked only while Amount is empty: words it cannot use stay, and its
    // press says why under them (`Run::use_amount`).
    let empty = run
        .amount()
        .trim()
        .is_empty()
        .then_some("Type an amount first.");
    let amount = div()
        .id("run-amount-hint")
        .when(keys, |field| field.with_tooltip("Focus Amount (A)"))
        .key_context("RunAmount")
        .w(px(if narrow { 76.0 } else { 84.0 }))
        .flex_none()
        .on_key_down(super::keys::listener(cx, amount_keys))
        .child(
            kit::TextField::new(
                ("run-amount", run.id().as_u128() as u64),
                run.amount().to_owned(),
            )
            .placeholder("Amount")
            .name("Amount")
            .tight()
            .focus(run.page.focus == Some(FocusTarget::Amount))
            .on_change(kit::on_edit(cx, |root, words: &str| {
                if let Some(run) = root.app.encounters.run_mut() {
                    // The words as typed: `dock::Amount::read` alone judges them.
                    run.edit_amount(words.to_owned());
                }
            })),
        );
    let parsed = Amount::read(run.amount()).ok();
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
        .hint(if act(Press::Heal) == Some(Act::Heal) {
            "Heal (Shift+Enter)"
        } else {
            "Heal"
        })
        .blocked(empty)
        .on_click(on_run(cx, move |run| run.use_amount(Press::Heal)));
    let temp = kit::Button::secondary("run-temp-hp", "Temp HP")
        .density(Density::Glance)
        .name("Replace temporary HP")
        .hint(if keys {
            "Replace temporary HP with this amount (T)"
        } else {
            "Replace temporary HP with this amount"
        })
        .when(keys && !narrow, |button| button.key("T"))
        .blocked(empty)
        .on_click(on_run(cx, move |run| run.use_amount(Press::TempHp)));
    let temp = if narrow {
        temp
    } else {
        temp.icon(icons::TEMP_HP)
    };
    let first = kit::h_flex()
        .gap(theme::XS)
        .min_h(Density::Glance.control())
        .when(run.page.hide_panel(), |row| {
            let hp = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
            let health = format!("{} HP", crate::design::fraction(hp(p.hp()), hp(p.max_hp)));
            row.child(kit::target(
                kit::v_flex()
                    .id("run-compact-name")
                    .flex_1()
                    .min_w_0()
                    .child(kit::text::one_line(Type::Strong, c.accent, title.clone()))
                    .child(kit::text::one_line(Type::Small, c.text, health))
                    .with_tooltip(title.clone()),
                format!("Selected: {title}"),
            ))
        })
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
    let second = if run
        .page
        .effect_open()
        .is_some_and(|key| key == run.state().participants[run.key_row()].key)
    {
        effect_line(run, cx).into_any_element()
    } else {
        selected_line(run, width, cx).into_any_element()
    };
    // The reference card shares its hint area with the armed controls.
    let hint = (run.page.hide_panel() || panel != Panel::Reference)
        .then(|| amount_feedback(run, panel, cx))
        .flatten();
    let controls = kit::v_flex().w_full().flex_none().gap(theme::XS);
    if run.page.hide_panel() {
        return controls.child(first).child(second).children(hint);
    }
    let side = crate::design::reader::human_label(&p.side);
    let identity = crate::library::creature::stat_identity(&p.definition);
    let actor = run.panel_row();
    let identity = if actor != index && run.armed().is_some() {
        format!("Action by {}", run.state().participants[actor].shown_name())
    } else if identity.is_empty() {
        side
    } else {
        format!("{side} · {identity}")
    };
    let heading = kit::h_flex()
        .gap(theme::S)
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
        .child(super::roster::life(
            p,
            theme::RUN_REGULAR,
            run.current() == Some(index),
        ))
        .child(
            kit::Button::quiet("run-edit", "Correct")
                .density(Density::Read)
                .selected(run.page.panel() == Panel::Record)
                .on_click(on_run(cx, |run| {
                    if run.page.panel() == Panel::Record {
                        run.page.show(Panel::Reference);
                        run.follow_with_keyboard();
                    } else {
                        run.page.show(Panel::Record);
                        run.focus_row(run.page.selected(), RowFocus::CorrectTotal);
                        run.page.request_close_lookup();
                    }
                })),
        );
    controls
        .child(
            kit::v_flex()
                .py(theme::XS)
                .px(theme::S)
                .relative()
                .map(kit::selected_look)
                .child(heading)
                .child(
                    kit::text::one_line(Type::Small, c.muted, identity.clone())
                        .italic()
                        .id("run-identity")
                        .with_tooltip(identity),
                ),
        )
        .child(first)
        .child(second)
        .children(hint)
}

/// Feedback belongs below both control rows, even beside Lookup.
pub(super) fn amount_feedback(
    run: &Run,
    panel: Panel,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    if let Some(reason) = run.amount_refusal() {
        return Some(
            kit::target(
                kit::status(&kit::Status::new(
                    icons::WARN,
                    reason.to_owned(),
                    colors().result.warning,
                )),
                reason.to_owned(),
            )
            .into_any_element(),
        );
    }
    if let Some(offer) = run.hit_offer() {
        let amount = offer.damage;
        return Some(
            kit::Button::secondary("run-hit-offer", format!("{amount} damage if it hits"))
                .density(Density::Read)
                .name(format!("If it hits: put {amount} damage in Amount"))
                .hint("Put the damage in Amount if it hits.")
                .when(!run.page.lookup_open(), |button| button.key("I"))
                .on_click(on_run(cx, Run::take_hit_offer))
                .into_any_element(),
        );
    }
    if let Some(action) = run.interrupted_action() {
        return Some(
            kit::Button::secondary("run-resume-action", action)
                .density(Density::Read)
                .full_width()
                .fit()
                .on_click(on_run(cx, Run::resume_action))
                .into_any_element(),
        );
    }
    run.target_hint(panel)
        .map(|hint| kit::secondary_text(hint).into_any_element())
}

/// Beside Notes, a letter in Amount goes on to the note with the digits before it.
/// Enter and Shift+Enter bubble to the same key table as the roster.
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
    if run.page.notes_open()
        && let Some(typed) = keys
            .key_char
            .as_ref()
            .filter(|typed| typed.chars().any(|c| c.is_alphabetic()) && !keys.modifiers.control)
    {
        run.for_note = Some(format!("{}{typed}", run.take_note_prefix()));
        run.page.focus = Some(FocusTarget::Side);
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
            run.dice_error = run.roll_dice(&expression).err();
        }
        cx.notify();
    };
    let result = run
        .dock_roll()
        .filter(|_| run.dice_error.is_none())
        .map(|(total, line, name)| {
            kit::h_flex()
                .gap(theme::XS)
                .min_w_0()
                .flex_1()
                .child(kit::target(
                    kit::text::one_line(
                        Type::Small,
                        c.muted,
                        if run.recharge_result().is_some() {
                            "Recharge d6".to_owned()
                        } else {
                            line.clone()
                        },
                    )
                    .id("run-dice-result")
                    .min_w_0()
                    .flex_1()
                    .with_tooltip(line),
                    name,
                ))
                .child(kit::text(Type::Strong, c.text, format!("= {total}")))
        });
    let field = div().key_context("RunField").w(px(86.0)).flex_none().child(
        kit::TextField::new(("run-dice", run.id().as_u128() as u64), run.dice.clone())
            .placeholder("1d20")
            .name("Dice")
            .tight()
            .on_change(kit::on_edit(cx, |root, words: &str| {
                if let Some(run) = root.app.encounters.run_mut() {
                    run.dice = words.to_owned();
                    run.dice_error = None;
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
        .children(run.dice_error.clone().map(|reason| {
            kit::target(
                kit::text(Type::Small, c.result.warning, reason.clone())
                    .flex_1()
                    .min_w_0(),
                reason,
            )
        }))
        .children(result)
}

fn selected_line(run: &Run, width: gpui::Pixels, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let index = run.page.selected();
    let p = &run.state().participants[index];
    let keys = !run.page.lookup_open() && run.key_row() == index;
    let conditions = kit::Button::quiet("run-dock-conditions", "Conditions")
        .icon(icons::OUTLINE)
        .density(Density::Read)
        .name("Conditions for this participant")
        .when(keys, |button| {
            button.hint("Conditions for this participant (C)")
        })
        .when(keys && width >= px(404.0), |button| button.key("C"))
        .selected(run.page.panel() == Panel::Conditions && run.key_row() == index)
        .on_click(on_run(cx, |run| {
            if run.page.panel() == Panel::Conditions && run.key_row() == run.page.selected() {
                run.page.show(Panel::Reference)
            } else {
                run.open_conditions_tab()
            }
        }));
    let concentration = p.concentrates();
    let action = if concentration { "Clear" } else { "Mark" };
    let shortcut = if keys { " (Shift+C)" } else { "" };
    let label = if concentration {
        "Concentrating"
    } else {
        "Concentrate"
    };
    let conc = toggle(
        "run-dock-conc",
        if width < px(404.0) { "Conc" } else { label },
        icons::CONCENTRATING,
        concentration,
        label,
    )
    .when(width >= px(404.0), |button| {
        button.reserve_label("Concentrating")
    })
    .hint(format!(
        "{action} concentration{shortcut}. It records your ruling only."
    ))
    .on_click(super::on_command(
        cx,
        Command::Concentration(index, !concentration),
    ));
    let effect = kit::Button::quiet("run-dock-effect", "Effect")
        .icon(icons::PIN)
        .density(Density::Read)
        .name("Effect: words for this row")
        .hint(if keys {
            "Pin words to this row, such as Bless 10 rounds (E)"
        } else {
            "Pin words to this row, such as Bless 10 rounds"
        })
        .when(keys && width >= px(320.0), |button| button.key("E"))
        .on_click(on_run(cx, Run::open_effect_field));
    // Leave room for the glyph of every action that can start a line.
    kit::button::line([conditions, conc, effect]).pl(theme::ICON_SLOT)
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
    let index = run.key_row();
    let p = &run.state().participants[index];
    let key = p.key.clone();
    let words = run
        .effect_fields
        .get(&key)
        .map(|field| field.words.clone())
        .unwrap_or_default();
    let focus = run.page.wants_row(&key, RowFocus::InlineEffect);
    let hint = format!("Effect on {}, such as Bless 10 rounds", p.shown_name());
    let typing = key.clone();
    let entering = key.clone();
    let escaping = key.clone();
    let error = run
        .effect_fields
        .get(&key)
        .and_then(|field| field.error.clone());
    kit::v_flex()
        .when(index != run.page.selected(), |column| {
            column.child(kit::secondary_text(format!("Effect on {}", p.shown_name())))
        })
        .key_context("RunField")
        .min_h(Density::Read.control())
        .on_key_down(super::keys::listener(
            cx,
            move |root: &mut SplatRoot, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                if let Some(run) = root.app.encounters.run_mut() {
                    run.effect_fields.remove(&escaping);
                    run.page.edit_effect(None);
                    run.page.focus = Some(FocusTarget::Amount);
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
                        run.effect_fields
                            .entry(typing.clone())
                            .or_default()
                            .edit(words);
                    }
                }))
                .on_enter(super::plain(cx, move |root, _, cx| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.submit_effect(&entering, true);
                    }
                    cx.notify();
                })),
        )
        .children(error.map(|words| kit::text(Type::Small, colors().result.warning, words)))
}
