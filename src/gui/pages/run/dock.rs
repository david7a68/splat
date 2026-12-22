//! The selected participant's fixed controls, and the free dice.
use super::{on_run, on_run_plain, on_value, run_field};
use crate::encounter_run::dock::{Act, Amount, Press};
use crate::encounter_run::{Command, FocusTarget, Panel, RowFocus, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Styled, Window, div, prelude::*, px,
};
use kit::WithTooltip as _;
use theme::{Density, Type, colors};

pub(super) fn render(
    run: &Run,
    panel: Panel,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let index = run.page.selected;
    let p = &run.state().participants[index];
    let title = p.shown_name();
    let compact = run.page.hide_panel;
    let narrow = compact || width < px(404.0);
    let empty = run.amount().trim().is_empty();
    let field = kit::TextField::new(
        ("run-amount", run.id().as_u128() as u64),
        run.amount().to_owned(),
    )
    .placeholder("Amount")
    .name("Amount")
    .tight()
    .focus(run.page.focus == Some(FocusTarget::Amount))
    .on_change(on_value(cx, |run, words: &str| {
        run.edit_amount(words.to_owned());
    }));
    let amount = div()
        .id("run-amount-hint")
        .with_tooltip("12 damages with Enter, +5 heals, =20 sets HP (A)")
        .key_context("RunAmount")
        .w(px(if narrow { 76.0 } else { 84.0 }))
        .flex_none()
        .on_key_down(super::keys::listener(cx, amount_keys))
        .child(field);
    let enter = Amount::read(run.amount())
        .and_then(|amount| amount.act(Press::Enter))
        .ok()
        .map(|(act, _)| act);
    let button = |id, words: &'static str, hint: &'static str, press, cx: &Context<SplatRoot>| {
        kit::Button::secondary(id, words)
            .density(Density::Glance)
            .hint(hint)
            .blocked(empty.then_some("Type an amount first."))
            .on_click(on_run(cx, move |run| run.use_amount(press)))
    };
    let saves = run.save_caster().is_some();
    let damage = button(
        "run-damage",
        if saves { "Apply" } else { "Damage" },
        "Apply damage. Temporary HP absorbs it first.",
        Press::Damage,
        cx,
    )
    .when(!narrow, |button| {
        button.key_when("Enter", enter == Some(Act::Damage))
    });
    let heal = button("run-heal", "Heal", "Heal (Shift+Enter)", Press::Heal, cx)
        .when(!narrow && enter == Some(Act::Heal), |button| {
            button.key("Enter")
        });
    let temp = button(
        "run-temp-hp",
        "Temp HP",
        "Replace temporary HP with this amount (T)",
        Press::TempHp,
        cx,
    )
    .name("Replace temporary HP")
    .when(!narrow, |button| button.icon(icons::TEMP_HP));
    let name = |ty| {
        let line = kit::text::one_line(ty, c.accent, title.clone());
        let line = super::cut("run-panel-title", line, title.clone());
        kit::target(line.flex_1(), format!("Selected: {title}"))
    };
    let first = kit::h_flex()
        .gap(theme::XS)
        .min_h(Density::Glance.control())
        .flex_wrap()
        .when(compact, |row| {
            let hp = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
            let health = format!("{} HP", crate::design::fraction(hp(p.hp()), hp(p.max_hp)));
            row.child(
                kit::v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(name(Type::Strong))
                    .child(kit::text::one_line(Type::Small, c.text, health)),
            )
        })
        .child(amount)
        .child(damage)
        .child(kit::gap(px(0.0)).w(theme::XS))
        .child(heal)
        .child(temp);
    let key = &run.state().participants[run.key_row()].key;
    let second = if run.page.effect_open.as_ref() == Some(key) {
        effect_line(run, cx).into_any_element()
    } else {
        selected_line(run, narrow, cx).into_any_element()
    };
    // The card shows the feedback beside its armed action.
    let hint = (compact || panel != Panel::Reference)
        .then(|| amount_feedback(run, panel, cx))
        .flatten();
    let controls = kit::v_flex().w_full().flex_none().gap(theme::XS);
    if compact {
        return controls.child(first).child(second).children(hint);
    }
    let side = crate::design::reader::human_label(&p.side);
    let actor = run.panel_row();
    let kind = crate::library::creature::stat_identity(&p.definition);
    let identity = if actor != index && run.armed().is_some() {
        format!("Action by {}", run.state().participants[actor].shown_name())
    } else if kind.is_empty() {
        side
    } else {
        format!("{side} · {kind}")
    };
    let correcting = run.page.panel == Panel::Record;
    let correct = kit::Button::quiet("run-edit", "Correct")
        .density(Density::Read)
        .selected(correcting)
        .on_click(on_run(cx, move |run| {
            if correcting {
                run.page.show(Panel::Reference);
                run.follow_with_keyboard();
            } else {
                run.page.show(Panel::Record);
                run.focus_row(run.page.selected, RowFocus::CorrectTotal);
                run.page.wants_side_closed = true;
            }
        }));
    let life = super::roster::life(p, theme::RUN_REGULAR, run.current() == Some(index));
    let heading = kit::h_flex()
        .gap(theme::S)
        .child(name(Type::Title))
        .child(life)
        .child(correct);
    let line = kit::text::one_line(Type::Small, c.muted, identity.clone()).italic();
    controls
        .child(
            kit::v_flex()
                .py(theme::XS)
                .px(theme::S)
                .relative()
                .map(kit::selected_look)
                .child(heading)
                .child(super::cut("run-identity", line, identity)),
        )
        .child(first)
        .child(second)
        .children(hint)
}

/// Why Amount was refused, the damage if it hits, the action to resume, or what Enter does.
pub(super) fn amount_feedback(
    run: &Run,
    panel: Panel,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if let Some(reason) = run.amount_refusal() {
        let warning = colors().result.warning;
        let status = kit::Status::new(icons::WARN, reason.to_owned(), warning);
        return Some(kit::target(kit::status(&status), reason.to_owned()).into_any_element());
    }
    if let Some(offer) = run.hit_offer() {
        let words = format!("{} damage if it hits", offer.damage);
        let button = kit::Button::secondary("run-hit-offer", words)
            .density(Density::Read)
            .hint("Put the damage in Amount if it hits.")
            .when(!run.page.lookup_open, |button| button.key("I"));
        return Some(
            button
                .on_click(on_run(cx, Run::take_hit_offer))
                .into_any_element(),
        );
    }
    if let Some(action) = run.interrupted_action() {
        let button = kit::Button::secondary("run-resume-action", action)
            .density(Density::Read)
            .full_width()
            .fit();
        return Some(
            button
                .on_click(on_run(cx, Run::resume_action))
                .into_any_element(),
        );
    }
    run.target_hint(panel)
        .map(|hint| kit::secondary_text(hint).into_any_element())
}

/// Beside Notes, a letter in Amount goes to the note with the digits before it.
fn amount_keys(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let keys = &event.keystroke;
    let letter =
        |typed: &&String| typed.chars().any(char::is_alphabetic) && !keys.modifiers.control;
    if let Some(run) = root.app.encounters.run_mut()
        && run.page.notes_open
        && let Some(typed) = keys.key_char.as_ref().filter(letter)
    {
        run.for_note = Some(format!("{}{typed}", run.take_note_prefix()));
        run.page.focus = Some(FocusTarget::Side);
        cx.stop_propagation();
        cx.notify();
    }
}

/// The free dice: an expression, Roll and the last total.
pub(super) fn dice(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let roll = |run: &mut Run| {
        let typed = run.dice.trim();
        let expression = if typed.is_empty() { "1d20" } else { typed }.to_owned();
        run.dice_error = run.roll_dice(&expression).err();
    };
    let field = kit::TextField::new(("run-dice", run.id().as_u128() as u64), run.dice.clone())
        .placeholder("1d20")
        .name("Dice")
        .tight()
        .on_change(on_value(cx, |run, words: &str| {
            run.dice = words.to_owned();
            run.dice_error = None;
        }))
        .on_enter(on_run_plain(cx, roll));
    let button = kit::Button::secondary("run-roll-dice", "Roll")
        .name("Roll dice")
        .density(Density::Read)
        .hint("Roll this expression. The result goes in the log.")
        .on_click(on_run(cx, roll));
    let answer = match (&run.dice_error, run.dock_roll()) {
        (Some(reason), _) => Some(
            kit::target(
                kit::text(Type::Small, c.result.warning, reason.clone())
                    .flex_1()
                    .min_w_0(),
                reason.clone(),
            )
            .into_any_element(),
        ),
        (None, Some((total, line, name))) => {
            let shown = match run.recharge_result() {
                Some(_) => "Recharge d6".to_owned(),
                None => line.clone(),
            };
            let words = kit::text::one_line(Type::Small, c.muted, shown);
            Some(
                kit::h_flex()
                    .gap(theme::XS)
                    .min_w_0()
                    .flex_1()
                    .child(kit::target(
                        div()
                            .min_w_0()
                            .child(super::cut("run-dice-result", words, line)),
                        name,
                    ))
                    .child(kit::text(Type::Strong, c.text, format!("= {total}")))
                    .into_any_element(),
            )
        }
        _ => None,
    };
    kit::h_flex()
        .gap(theme::S)
        .flex_none()
        .py(theme::S)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(kit::secondary_text("Dice"))
        .child(run_field(field).w(px(86.0)).flex_none())
        .child(button)
        .children(answer)
}

fn selected_line(run: &Run, narrow: bool, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let index = run.page.selected;
    let p = &run.state().participants[index];
    let keys = !narrow && !run.page.lookup_open && run.key_row() == index;
    let open = run.page.panel == Panel::Conditions && run.key_row() == index;
    let conditions = kit::Button::quiet("run-dock-conditions", "Conditions")
        .icon(icons::OUTLINE)
        .density(Density::Read)
        .name("Conditions for this participant")
        .hint("Conditions for this participant (C)")
        .when(keys, |button| button.key("C"))
        .selected(open)
        .on_click(on_run(cx, move |run| {
            if open {
                run.page.show(Panel::Reference)
            } else {
                run.open_conditions_tab()
            }
        }));
    let on = p.concentrates();
    let action = if on { "Clear" } else { "Mark" };
    let concentration = kit::Button::quiet(
        "run-dock-conc",
        if on { "Concentrating" } else { "Concentrate" },
    )
    .reserve_label("Concentrating")
    .icon(icons::CONCENTRATING)
    .density(Density::Read)
    .selected(on)
    .hint(format!(
        "{action} concentration (Shift+C). It records your ruling only."
    ))
    .on_click(super::on_command(cx, Command::Concentration(index, !on)));
    let effect = kit::Button::quiet("run-dock-effect", "Effect")
        .icon(icons::PIN)
        .density(Density::Read)
        .name("Effect: words for this row")
        .hint("Pin words to this row, such as Bless 10 rounds (E)")
        .when(keys, |button| button.key("E"))
        .on_click(on_run(cx, Run::open_effect_field));
    kit::button::line([conditions, concentration, effect]).pl(theme::ICON_SLOT)
}

/// The effect's words for the keyboard's row, in place of the actions.
fn effect_line(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let index = run.key_row();
    let p = &run.state().participants[index];
    let hint = format!("Effect on {}, such as Bless 10 rounds", p.shown_name());
    kit::v_flex()
        .when(index != run.page.selected, |column| {
            column.child(kit::secondary_text(format!("Effect on {}", p.shown_name())))
        })
        .min_h(Density::Read.control())
        .children(effect_field(run, index, ("run-effect", &hint, true), cx))
}

/// The field for an effect's words, and why the last ones were refused.
pub(super) fn effect_field(
    run: &Run,
    index: usize,
    (id, hint, inline): (&'static str, &str, bool),
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let key = run.state().participants[index].key.clone();
    let draft = run.effect_fields.get(&key).cloned().unwrap_or_default();
    let focus = if inline {
        RowFocus::InlineEffect
    } else {
        RowFocus::OtherEffect
    };
    let field = kit::TextField::new(ElementId::Name(format!("{id}-{key}").into()), draft.words)
        .placeholder(hint.to_owned())
        .name(if inline { "Effect" } else { "Other effect" })
        .focus(run.page.wants_row(&key, focus))
        .on_change(on_value(cx, {
            let key = key.clone();
            move |run, words: &str| {
                run.effect_fields
                    .entry(key.clone())
                    .or_default()
                    .edit(words)
            }
        }))
        .on_enter(on_run_plain(cx, {
            let key = key.clone();
            move |run| run.submit_effect(&key, inline)
        }))
        .on_escape(on_run_plain(cx, move |run| {
            run.effect_fields.remove(&key);
            run.page.effect_open = None;
            run.page.focus = super::is_running(run).then_some(FocusTarget::Amount);
        }));
    let mut parts = vec![run_field(field).flex_1().into_any_element()];
    if let Some(words) = draft.error {
        parts.push(kit::text(Type::Small, colors().result.warning, words).into_any_element());
    }
    parts
}
