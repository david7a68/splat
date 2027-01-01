//! The selected participant's fixed controls, and the free dice.
use super::keys::RunKey;
use super::{measure, named, on_run, on_run_plain, on_value, run_field};
use crate::encounter_run::attack::Enter;
use crate::encounter_run::dock::Act;
use crate::encounter_run::dying::Fate;
use crate::encounter_run::view::FightAction;
use crate::encounter_run::{Field, FocusTarget, Panel, RowFocus, Run, view};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::*, px,
};
use kit::WithTooltip as _;
use theme::{Density, Type, TypeFace, colors};

pub(super) fn render(
    run: &Run,
    panel: Panel,
    width: Pixels,
    turn: f32,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let index = run.page.selected;
    let p = &run.rows()[index];
    // Of several targets the panel names none as the one. What acts on one creature waits then.
    let several = run.several();
    let count = several.map(|count| crate::design::count(count, "target", "targets"));
    let title = count.clone().unwrap_or_else(|| p.shown_name());
    let names = several.map(|_| {
        let names = run.named_targets().into_iter();
        let names: Vec<_> = names.map(|row| run.rows()[row].shown_name()).collect();
        names.join(", ")
    });
    let one = several.map(|_| view::ONE_FIRST);
    let beside = run.page.hide_panel;
    let elsewhere = !beside && panel != Panel::Reference;
    let narrow = width < px(404.0);
    let empty = run.amount().trim().is_empty();
    let id = gpui::ElementId::Name(format!("run-amount-{}-{}", run.id(), p.key).into());
    let field = kit::TextField::new(id, run.amount().to_owned())
        .placeholder("Amount")
        .name("Amount")
        .tight()
        .on_change(on_value(cx, |run, words: &str| {
            run.edit_amount(words.to_owned());
        }));
    // What the DM types goes on. A roll, and a number that came back, is one thing: a digit takes
    // its place. A click or Tab selects the one that came back too.
    let field = match run.page.focus {
        Some(FocusTarget::TypeAmount) => field.focus_typed(),
        Some(FocusTarget::Amount) if run.amount_goes_on() => field.focus(true),
        Some(FocusTarget::Amount) => field.focus_selected(true),
        _ => field,
    };
    let field = match run.amount_typed() && !run.amount_goes_on() {
        true => field.number(),
        false => field,
    };
    let amount = div()
        .id("run-amount-hint")
        .with_tooltip("12 damages with Enter, +5 heals, =20 sets HP (A)")
        .key_context("RunAmount")
        .capture_any_mouse_down(on_value(cx, |run, _| run.amount_is_for_targets()))
        .w(px(if narrow { 76.0 } else { 84.0 }))
        .flex_none()
        .child(field);
    let enter = run.amount_action();
    let button = |id, words: &'static str, hint: &'static str, press, cx: &Context<SplatRoot>| {
        kit::Button::secondary(id, words)
            .density(Density::Glance)
            .when(narrow, kit::Button::compact)
            .hint(hint)
            .blocked(empty.then_some("Type an amount first."))
            .on_click(on_run(cx, move |run| run.use_amount(press)))
    };
    // The main button is what Enter does, and Enter goes on in each state. Its words give the id:
    // a double click on `Attack` does not press `Damage`, which comes to its place.
    let saves = run.save_caster().is_some();
    let player = run.player(run.panel_row());
    let (words, hint, goes_on) = match run.enter_does() {
        Some(Enter::Apply) if run.review_damage() => (
            "Review",
            "Return this damage to the row to decide the save.",
            true,
        ),
        Some(Enter::Pass) => ("Go on", "The attack deals nothing.", true),
        Some(Enter::MarkSave) => ("Mark", "Mark the result of the death save.", true),
        Some(Enter::Target(_)) if saves || player => ("Target", "Make this row a target.", true),
        Some(Enter::Target(_)) => ("Attack", "Roll against this row.", true),
        // `Roll damage` shows the key itself where the action's controls stand.
        Some(Enter::RollDamage) if elsewhere || !saves => {
            let hint = match several {
                Some(_) => "One roll for all targets.",
                None => "Roll the damage of this action.",
            };
            ("Roll damage", hint, true)
        }
        _ => (
            if saves { "Apply" } else { "Damage" },
            "Apply damage. Temporary HP absorbs it first. Ctrl+click a row to add a target.",
            false,
        ),
    };
    let waits = enter.and_then(|act| run.damage_waits(act));
    let damage = kit::Button::secondary(named(format!("run-damage-{words}")), words)
        .reserve_label("Damage")
        .density(Density::Glance)
        .hint(hint)
        .blocked(
            waits
                .as_deref()
                .or((empty && !goes_on).then_some("Type an amount first.")),
        )
        .when(narrow, kit::Button::compact)
        .key_when(
            "Enter",
            goes_on || (enter == Some(Act::Damage) && waits.is_none()),
        )
        .on_click(on_run(cx, move |run| match goes_on {
            true => run.enter(),
            false => run.use_amount(Some(Act::Damage)),
        }));
    let heal = button(
        "run-heal",
        "Heal",
        "Heal (Shift+Enter)",
        Some(Act::Heal),
        cx,
    )
    .when(!narrow && enter == Some(Act::Heal), |button| {
        button.key("Enter")
    });
    let temp = button(
        "run-temp-hp",
        "Temp HP",
        "Give this amount as temporary HP. A higher value stays (Alt+T)",
        Some(Act::TempHp),
        cx,
    )
    .name("Give temporary HP");
    let ink = match several.is_none() && run.current() == Some(index) {
        true => c.turn.current,
        false => c.text,
    };
    let title_width = measure::width(window, Type::Title, &title);
    let name = kit::text::one_line(Type::Title, ink, title.clone());
    let name = kit::roll_link::fight_heading(name, run.armed().is_some(), window, cx);
    let name = kit::target(name.flex_1(), format!("Selected: {title}"));
    let first = kit::h_flex()
        .gap(theme::XS)
        .min_h(Density::Glance.control())
        .flex_wrap()
        .child(amount)
        .child(damage)
        .child(kit::gap(px(0.0)).w(theme::XS))
        .child(heal)
        .child(temp);
    let second = if run.page.effect_open.as_ref() == Some(&p.key) {
        effect_line(run, index, cx).into_any_element()
    } else {
        selected_line(run, narrow, cx).into_any_element()
    };
    let hint = (beside || panel != Panel::Reference)
        .then(|| amount_feedback(run, panel, cx))
        .flatten();
    let controls = kit::v_flex().w_full().flex_none().gap(theme::XS);
    let verdict = elsewhere.then(|| verdict(run, turn)).flatten();
    let own = head_is_own(run);
    let identity = run.acted_on().or(names).unwrap_or_else(|| {
        let side = crate::design::reader::human_label(&p.side);
        match crate::library::creature::stat_identity(&p.definition) {
            kind if kind.is_empty() => side,
            kind => format!("{side} · {kind}"),
        }
    });
    let correcting = !beside && run.page.panel == Panel::Record;
    let correct = kit::Button::quiet("run-edit", "Edit")
        .density(Density::Read)
        .blocked(one.filter(|_| !correcting))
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
    // The name comes before the last change of HP, which the row has too.
    let beside_name = width - title_width - correct.width(window) - theme::S * 4.0;
    let life = several.is_none().then(|| {
        let column = Some(beside_name);
        super::roster::life(run, index, theme::RUN_REGULAR, column, None, window)
    });
    let heading = kit::h_flex()
        .gap(theme::S)
        .child(name)
        .children(life)
        .child(correct);
    let under = head_line(
        run,
        index,
        own,
        identity,
        (width - theme::S * 2.0, window),
        cx,
    );
    controls
        .child(
            kit::v_flex()
                .py(theme::XS)
                .px(theme::S)
                .relative()
                .map(kit::selected_look)
                .child(heading)
                .child(under),
        )
        .child(first)
        .child(second)
        .children(verdict)
        .children(hint)
}

/// The head is about one creature, and no other one acts on it.
fn head_is_own(run: &Run) -> bool {
    run.several().is_none() && run.acted_on().is_none()
}

/// The head has the death saves. While it names targets, they stand where the panel says whose they are.
pub(super) fn head_has_saves(run: &Run) -> bool {
    head_is_own(run) && run.rows()[run.page.selected].shows_death_saves()
}

/// The line under the name keeps one height, so that the next creature moves nothing: who acts on it
/// or the names of the targets, else the death saves, else its conditions and the DM's note, else what
/// the creature is.
fn head_line(
    run: &Run,
    index: usize,
    own: bool,
    identity: String,
    (room, window): (Pixels, &Window),
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let p = &run.rows()[index];
    let line = kit::h_flex().h(Density::Read.control()).min_w_0();
    if head_has_saves(run) {
        return line.child(super::correct::death_saves_line(run, index, room, cx));
    }
    let states = match own {
        true => super::roster::States::of_head(run, index),
        false => Vec::new(),
    };
    let plain = states.is_empty();
    let line = line.gap(theme::S);
    let note = p.note_line().filter(|_| own);
    let beside = match note {
        Some(_) => theme::S + theme::XL + measure::FEW_LETTERS,
        None => px(0.0),
    };
    let line = line.children((!plain).then(|| head_states(p, states, room - beside, window)));
    if let Some(note) = note {
        let words = format!("{} {note}", icons::NOTES);
        let words = kit::text::one_line(Type::Small, c.text, words);
        let words = super::cut("run-head-note", words, p.notes.trim().to_owned());
        let open = on_run(cx, move |run| run.inspect_record(index, RowFocus::Note));
        let words = words.flex_1().cursor_pointer().on_click(open);
        let name = format!("Note on {}: {note}", p.shown_name());
        return line.child(kit::named_target(words, gpui::Role::Button, name));
    }
    if !plain {
        return line;
    }
    let words = kit::text::one_line(Type::Small, c.muted, identity.clone()).italic();
    line.child(kit::target(words, identity))
}

/// The conditions and effects in words, where the row can only count them. What has no room is
/// counted, and the hint has it.
fn head_states(
    p: &crate::encounter_run::Participant,
    states: Vec<(String, gpui::Hsla)>,
    room: Pixels,
    window: &Window,
) -> impl IntoElement {
    const DOT: &str = "\u{a0}·\u{a0}";
    let width = |words: &str| measure::width(window, Type::Body, words).ceil();
    let all = states.iter().map(|(words, _)| words.as_str());
    let whole = Vec::from_iter(all.clone()).join(" · ");
    let name = kit::fact::words(&format!("Conditions of {}", p.shown_name()), all);
    let count = states.len();
    let more = |shown: usize| match count - shown {
        0 => String::new(),
        more => format!("{DOT}+{more}"),
    };
    let taken = |shown: usize| {
        let parts = states[..shown].iter().map(|(words, _)| width(words));
        let dots = width(DOT) * (shown - 1) as f32;
        parts.fold(dots + width(&more(shown)), |sum, part| sum + part)
    };
    let shown = (1..=count).rev().find(|shown| taken(*shown) <= room);
    let shown = shown.unwrap_or(1);
    let more = more(shown);
    let muted = |words: String| kit::text(Type::Body, colors().muted, words);
    let left = room - width(&more);
    let parts = states.into_iter().take(shown).enumerate();
    let parts = parts.flat_map(|(at, (words, color))| {
        // Only one that is alone here can be too long.
        let words = match shown {
            1 => measure::fit_name(window, Type::Body, &words, left),
            _ => words,
        };
        let dot = (at > 0).then(|| muted(DOT.to_owned()));
        dot.into_iter().chain([kit::text(Type::Body, color, words)])
    });
    let more = (!more.is_empty()).then(|| muted(more));
    let line = kit::flex_row()
        .id("run-head-states")
        .flex_none()
        .whitespace_nowrap()
        .children(parts.chain(more).map(|part| part.flex_none()))
        .with_tooltip(whole);
    kit::target(line, name)
}

/// How far the die of the last roll still has to turn. `die` gives it to the line of that roll.
pub(super) fn die_turn(run: &Run, window: &mut Window, cx: &mut Context<SplatRoot>) -> f32 {
    let id = ("run-die", run.id().as_u128() as u64);
    let natural = run.natural().map(|(natural, _)| natural);
    kit::d20::turn(id, natural, window, cx)
}

/// `attack`: the die is in the verdict of an attack.
pub(super) fn die(run: &Run, face: i64, attack: bool, turn: f32) -> gpui::Div {
    let last = run.natural().is_some_and(|(_, on)| on == attack);
    kit::d20::die(face, if last { turn } else { 0.0 })
}

/// One line in one size: the verdict, the total and the damage. The die of a natural 20 or a
/// natural 1 stands in place of the total.
pub(super) fn verdict(run: &Run, turn: f32) -> Option<AnyElement> {
    let c = colors();
    let strike = run.strike()?;
    let mut words: Vec<_> = strike.words().into_iter().map(str::to_owned).collect();
    let (color, crit) = match (strike.hit, strike.natural) {
        (Some(true), Some(20)) => (kit::d20::color(20), Some("Crit".to_owned())),
        (Some(true), _) => (c.result.success, None),
        (Some(false), _) => (c.muted, None),
        (None, _) => (c.text, None),
    };
    let first = crit.or_else(|| words.first().cloned())?;
    let total = words.get(1).filter(|_| strike.natural.is_none()).cloned();
    let typed = || strike.typed().then(|| "type the damage".to_owned());
    let damage = run.pending_words().or_else(typed);
    words.extend(damage.clone());
    let word = |color, words| kit::text(Type::Title, color, words);
    let line = kit::wrapping_row()
        .id("run-verdict")
        .gap_x(theme::S)
        .min_h(Type::Small.line_px() * 2.0)
        .children(strike.natural.map(|face| die(run, face, true, turn)))
        .child(word(color, first))
        .children(total.map(|total| word(c.text, total)))
        .children(damage.map(|damage| word(c.accent, damage)))
        .with_tooltip(strike.detail.join("\n"));
    Some(kit::named_target(line, gpui::Role::Status, words.join(" · ")).into_any_element())
}

/// What a death save says, as large as the verdict of an attack, until Enter marks it.
pub(super) fn death_verdict(run: &Run, turn: f32) -> Option<AnyElement> {
    let c = colors();
    let (fate, rolled) = run.death_save()?;
    let color = match fate {
        Fate::Success => c.result.success,
        Fate::Rises => kit::d20::color(20),
        Fate::Failure | Fate::TwoFailures => c.result.error,
    };
    let word = |color, words: String| kit::text(Type::Title, color, words);
    let face = rolled.natural_face();
    let total = face.is_none().then(|| rolled.total.to_string());
    let words = [Some(fate.words().to_owned()), total.clone()];
    let words = Vec::from_iter(words.into_iter().flatten()).join(" · ");
    let line = kit::wrapping_row()
        .id("run-death-verdict")
        .gap_x(theme::S)
        .min_h(Type::Small.line_px() * 2.0)
        .children(face.map(|face| die(run, face, false, turn)))
        .child(word(color, fate.words().to_owned()))
        .children(total.map(|total| word(c.text, total)))
        .child(kit::secondary_text("Enter marks it."))
        .with_tooltip(rolled.line());
    Some(kit::named_target(line, gpui::Role::Status, words).into_any_element())
}

/// Use the same answer for the visible key and the hint, including on a narrow card.
fn shortcut(
    button: kit::Button,
    run: &Run,
    key: RunKey,
    click: Option<FightAction>,
    show: bool,
    hint: impl FnOnce(&str) -> String,
) -> kit::Button {
    let active = click.is_some_and(|act| key.matches(run, act));
    let label = key.label();
    let suffix = if active {
        format!(" ({label})")
    } else {
        String::new()
    };
    button
        .hint(hint(&suffix))
        .when(show, |button| button.key_slot(label, active))
}

/// One press gives the other verdict.
pub(super) fn overrule(run: &Run, cx: &Context<SplatRoot>) -> Option<kit::Button> {
    let strike = run.strike().filter(|strike| !strike.words().is_empty())?;
    let hits = strike.hit != Some(false);
    let (words, key) = match hits {
        true => ("Make it a miss", RunKey::Miss),
        false => ("Make it a hit", RunKey::Hit),
    };
    let act = FightAction::RuleHit(!hits);
    let button = kit::Button::secondary("run-overrule", words)
        .density(Density::Read)
        .on_click(on_run(cx, move |run| act.apply(run)));
    Some(shortcut(button, run, key, Some(act), true, |key| {
        format!("Your ruling{key}. The damage goes with it.")
    }))
}

/// One press can answer them all.
pub(super) fn many_open_saves(run: &Run) -> bool {
    run.targets().len() > 1 && run.next_save().is_some()
}

pub(super) fn refusal(run: &Run) -> Option<AnyElement> {
    let reason = run.amount_refusal()?;
    let status = kit::Status::new(icons::WARN, reason.clone(), colors().result.warning);
    Some(kit::target(kit::status(&status), reason).into_any_element())
}

pub(super) fn amount_feedback(
    run: &Run,
    panel: Panel,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if many_open_saves(run) {
        let words = match run.open_saves().len() == run.targets().len() {
            true => "All failed",
            false => "Others failed",
        };
        let fail = kit::Button::secondary("run-fail-saves", words)
            .density(Density::Read)
            .fit()
            .hint("Record a failed save for each target that has none.")
            .on_click(on_run(cx, Run::fail_open_saves));
        // Over the card the line of the action has the words.
        let apart = panel != Panel::Reference || run.page.hide_panel;
        let hint = || {
            let hint = run.target_hint(panel);
            hint.map(|hint| kit::secondary_text(hint).into_any_element())
        };
        let words = apart.then(|| refusal(run).or_else(hint)).flatten();
        let column = kit::v_flex().gap(theme::XS).children(words);
        return Some(column.child(kit::h_flex().child(fail)).into_any_element());
    }
    if let Some(refusal) = refusal(run) {
        return Some(refusal);
    }
    if let Some(button) = overrule(run, cx).filter(|_| !run.page.hide_panel) {
        return Some(kit::h_flex().child(button).into_any_element());
    }
    if let Some((words, name)) = run.again() {
        let label = format!("{words} against {name}");
        let method = if run.player(run.panel_row()) {
            "Player rolls"
        } else {
            "Normal roll"
        };
        let spoken = format!("{label}. {method}");
        let act = FightAction::Repeat;
        let button = kit::Button::secondary("run-again", label)
            .density(Density::Read)
            .fit()
            .name(spoken.clone())
            .on_click(on_run(cx, move |run| act.apply(run)));
        let key = RunKey::Repeat;
        let button = shortcut(button, run, key, Some(act), true, |key| {
            format!(
                "{spoken}{key}. To change the target or roll with advantage or disadvantage, choose the action on the card."
            )
        });
        // Use the line below the button so a narrow card keeps the target's name.
        let repeat = kit::v_flex()
            .id("run-repeat")
            .items_start()
            .gap(theme::XS)
            .child(button)
            .child(kit::secondary_text(method));
        return Some(repeat.into_any_element());
    }
    if let Some(action) = run.waiting_action() {
        let button = kit::Button::secondary("run-resume-action", action);
        let button = button.density(Density::Read).fit();
        return Some(
            button
                .on_click(on_run(cx, Run::resume_action))
                .into_any_element(),
        );
    }
    run.target_hint(panel)
        .map(|hint| kit::secondary_text(hint).into_any_element())
}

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
    let answer = kit::h_flex().gap(theme::XS).min_w_0().flex_1();
    let answer = match (&run.dice_error, run.dock_roll()) {
        (Some(reason), _) => answer.child(kit::target(
            kit::text(Type::Small, c.result.warning, reason.clone()),
            reason.clone(),
        )),
        (None, Some(roll)) => {
            let total = roll.total;
            let detail = format!("Roll {} · {}", run.dice_rolls, roll.dice_words());
            let words = kit::text::one_line(Type::Small, c.muted, detail);
            let sum = kit::text(Type::Strong, c.text, format!("= {total}")).flex_none();
            answer
                .child(words)
                .child(kit::target(sum, format!("Rolled {total}")))
        }
        _ => answer,
    };
    kit::h_flex()
        .relative()
        .child(kit::results::keep_tools_clear())
        .gap(theme::S)
        .flex_none()
        .py(theme::S)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(kit::secondary_text("Dice"))
        .child(run_field(field).w(px(86.0)).flex_none())
        .child(button)
        .child(answer)
}

fn selected_line(run: &Run, narrow: bool, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let index = run.page.selected;
    let p = &run.rows()[index];
    let open = run.page.panel == Panel::Conditions;
    let several = run.several();
    let who = several.map_or_else(
        || "this participant".to_owned(),
        |count| format!("{count} targets"),
    );
    let act = FightAction::Conditions(index);
    let conditions = kit::Button::quiet("run-dock-conditions", "Conditions")
        .icon(icons::OUTLINE)
        .density(Density::Read)
        .name(format!("Conditions for {who}"))
        .selected(open)
        .on_click(on_run(cx, move |run| {
            if open {
                super::panel::leave(run)
            } else {
                act.apply(run)
            }
        }));
    // When already open the button closes Conditions, while C moves into the grid.
    let conditions = shortcut(
        conditions,
        run,
        RunKey::Conditions,
        (!open).then_some(act),
        !narrow,
        |key| format!("Conditions for {who}{key}"),
    );
    let on = several.is_none() && p.concentrates();
    let action = if on { "Clear" } else { "Mark" };
    let act = run.concentration_action(index);
    let blocked = match act {
        FightAction::Refuse(why) => Some(why),
        _ => None,
    };
    let concentration = kit::Button::quiet(
        "run-dock-conc",
        if on { "Concentrating" } else { "Concentrate" },
    )
    .reserve_label("Concentrating")
    .icon(icons::CONCENTRATING)
    .density(Density::Read)
    .selected(on)
    .blocked(blocked)
    .on_click(on_run(cx, move |run| act.apply(run)));
    let concentration = shortcut(
        concentration,
        run,
        RunKey::Concentration,
        Some(act),
        false,
        |key| format!("{action} concentration{key}. It records your ruling only."),
    );
    let act = FightAction::Effect(index);
    let (name, hint) = match several {
        Some(count) => {
            let name = effect_name("Effect", count);
            (name.clone(), name)
        }
        None => (
            "Effect: words for this row".to_owned(),
            "Pin words to this row".to_owned(),
        ),
    };
    let effect = kit::Button::quiet("run-dock-effect", "Effect")
        .icon(icons::PIN)
        .density(Density::Read)
        .name(name)
        .on_click(on_run(cx, move |run| act.apply(run)));
    let effect = shortcut(effect, run, RunKey::Effect, Some(act), !narrow, |key| {
        format!("{hint}, such as Bless 10 rounds{key}")
    });
    kit::button::line([conditions, concentration, effect]).pl(theme::ICON_SLOT)
}

fn effect_name(label: &str, count: usize) -> String {
    format!("{label} on {count} targets")
}

fn effect_line(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let name = run.several().map_or_else(
        || format!("Effect on {}", run.rows()[index].shown_name()),
        |count| effect_name("Effect", count),
    );
    let hint = format!("{name}, such as Bless 10 rounds");
    kit::v_flex()
        .min_h(Density::Read.control())
        .children(effect_field(run, index, ("run-effect", &hint, true), cx))
}

pub(super) fn effect_field(
    run: &Run,
    index: usize,
    (id, hint, inline): (&'static str, &str, bool),
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let key = run.rows()[index].key.clone();
    let words = run
        .typed(&key, Field::Effect)
        .unwrap_or_default()
        .to_owned();
    let empty = words.is_empty();
    let refused = run.effect_refusal(&key).map(str::to_owned);
    let focus = if inline {
        RowFocus::InlineEffect
    } else {
        RowFocus::OtherEffect
    };
    let label = if inline { "Effect" } else { "Other effect" };
    let name = run
        .several()
        .map_or_else(|| label.to_owned(), |count| effect_name(label, count));
    let field = kit::TextField::new(named(format!("{id}-{key}")), words)
        .placeholder(hint.to_owned())
        .name(name)
        .focus(run.page.wants_row(&key, focus))
        .on_change(on_value(cx, {
            let key = key.clone();
            move |run, words: &str| run.type_in(&key, Field::Effect, words)
        }))
        .on_enter(on_run_plain(cx, {
            let key = key.clone();
            move |run| run.submit_effect(&key)
        }))
        .on_blur(on_run_plain(cx, {
            let key = key.clone();
            move |run| run.leave_effect(&key)
        }))
        .on_escape(on_run_plain(cx, move |run| {
            run.take_typed(&key, Field::Effect);
            run.page.effect_open = None;
            run.page.focus = super::is_running(run).then_some(FocusTarget::Amount);
        }));
    let field = run_field(field).flex_1();
    let field = field.when(empty, |field| field.key_context("RunEffectEmpty"));
    let mut parts = vec![field.into_any_element()];
    if let Some(words) = refused {
        parts.push(kit::text(Type::Small, colors().result.warning, words).into_any_element());
    }
    parts
}
