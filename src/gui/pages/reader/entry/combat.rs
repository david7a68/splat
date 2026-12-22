//! Live controls in a creature's entry. The run owns the values; what is open and where the
//! sections are belong to this window and this participant's row.
use super::{Out, parts, stat_block};
use crate::design::memo::{Memo, Revision};
use crate::design::signed;
use crate::encounter_run::{Condition, effect::Time};
use crate::gui::{icons, kit, theme};
use crate::library::creature::{self, ABILITIES, stat};
use crate::library::spells::{SpellLine, SpellTile};
use crate::rolls::{self, Chip, plain};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::WithTooltip;
use kit::reveal::Align;
use splat::content::Entry;
use splat::content::dice_text::{self, D20, DamagePart, RollLink};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use theme::{Density, S, Type, XS, colors};

#[derive(Default)]
pub(crate) struct Reading {
    row: Option<(uuid::Uuid, String)>,
    revision: Option<Revision>,
    actions: Memo<(Revision, Revision), bool>,
    state: Rc<RefCell<Position>>,
}

#[derive(Default)]
struct Position {
    prose: HashMap<String, SharedString>,
    anchors: Vec<(&'static str, Pixels)>,
    open: Option<String>,
    reveal: Option<String>,
}

pub(crate) struct Change {
    pub condition: Condition,
    pub restore: bool,
}

type OnChange = Rc<dyn Fn(&Change, &mut Window, &mut App)>;

pub(crate) struct Card {
    state: Rc<RefCell<Position>>,
    sections: Vec<&'static str>,
    counters: Vec<Condition>,
    change: OnChange,
}

impl Reading {
    pub(crate) fn select(&mut self, run: uuid::Uuid, key: &str, revision: Revision) {
        let row = Some((run, key.to_owned()));
        if self.row != row {
            self.row = row;
            self.state = Rc::default();
        }
        if self.revision.replace(revision) != Some(revision) {
            self.state.borrow_mut().prose.clear();
        }
    }

    pub(crate) fn has_actions(
        &mut self,
        index: Option<Revision>,
        read: impl FnOnce() -> bool,
    ) -> bool {
        match self.revision.zip(index) {
            Some(key) => *self.actions.get_or(key, read),
            None => read(),
        }
    }

    pub(crate) fn card(
        &self,
        conditions: &[Condition],
        change: impl Fn(&Change, &mut Window, &mut App) + 'static,
    ) -> Card {
        let counters = conditions.iter();
        Card {
            state: self.state.clone(),
            sections: Vec::new(),
            counters: counters
                .filter(|c| matches!(c.time(), Some(Time::Uses { .. })))
                .cloned()
                .collect(),
            change: Rc::new(change),
        }
    }

    pub(crate) fn shortcuts(
        &self,
        scroll: &ScrollHandle,
        button: impl Fn(&'static str) -> kit::Button,
    ) -> Option<AnyElement> {
        let mut anchors = self.state.borrow().anchors.clone();
        if anchors.len() < 2 {
            return None;
        }
        anchors.insert(0, ("Stats", px(0.)));
        let y = -scroll.offset().y;
        let at_end = y > px(0.) && y >= scroll.max_offset().y - theme::HAIRLINE_WIDTH;
        let passed = |(_, top): &&(&str, Pixels)| at_end || *top <= y + theme::M;
        let active = anchors.iter().rev().find(passed).map(|(name, _)| *name);
        let links = anchors.iter().map(|&(name, top)| {
            let scroll = scroll.clone();
            let jump = button(name)
                .density(Density::Read)
                .on_click(move |_, window, _| {
                    let y = top.min(scroll.max_offset().y);
                    scroll.set_offset(gpui::point(px(0.0), -y));
                    window.refresh();
                });
            let bar = div().h(theme::FOCUS_WIDTH).w_full();
            kit::v_flex()
                .child(jump)
                .child(bar.when(active == Some(name), |bar| {
                    kit::target(bar, format!("Active section: {name}")).bg(colors().turn.current)
                }))
        });
        let row = kit::h_flex().justify_between().flex_wrap();
        Some(row.children(links).into_any_element())
    }
}

pub(super) fn section(out: &mut Out<'_>, title: &str) {
    let name = match title.trim_start_matches('#').trim() {
        "Actions" => "Actions",
        "Reactions" => "Reactions",
        "Legendary Actions" => "Legendary",
        "Spellcasting" => "Spells",
        _ => return,
    };
    let Some((card, scroll)) = out.view.combat.as_mut().zip(out.view.jump.clone()) else {
        return;
    };
    if card.sections.contains(&name) {
        return;
    }
    card.sections.push(name);
    let state = card.state.clone();
    let measure = move |bounds: gpui::Bounds<Pixels>, window: &mut Window, _: &mut App| {
        let top = bounds.top() - scroll.bounds().top() - scroll.offset().y;
        let anchors = &mut state.borrow_mut().anchors;
        match anchors.iter_mut().find(|(n, _)| *n == name) {
            Some((_, old)) if (*old - top).abs() <= px(0.5) => return,
            Some((_, old)) => *old = top,
            None => anchors.push((name, top)),
        }
        kit::refresh_next_frame(window);
    };
    out.push(gpui::canvas(measure, |_, (), _, _| {}).h(px(0.)).w_full());
}

fn roll(out: &Out<'_>, id: &str, label: &str, link: RollLink) -> gpui::Stateful<gpui::Div> {
    let keyboard = out.keyboard(id);
    let source = out.text.rolls.clone();
    let id = out.child(id.to_owned());
    let number = kit::RollNumber::new(id, label.to_owned(), Type::Body, link, source).in_reader(
        &keyboard.focus,
        keyboard.ring,
        out.ctx.as_ref(),
    );
    keyboard.on(number, label)
}

pub(super) fn head(out: &mut Out<'_>, entry: &Entry) {
    let c = colors();
    let Some(values) = &out.view.values else {
        return;
    };
    let ac = values.armor_class.map_or("—".into(), |n| n.to_string());
    let mut summary = kit::h_flex()
        .flex_wrap()
        .justify_between()
        .gap_x(S)
        .child(kit::text(Type::Strong, c.text, format!("AC {ac}")));
    if let Some(bonus) = values.initiative {
        let link = RollLink::d20(D20::Check, bonus, "Initiative");
        let label = format!("Init {}", signed(bonus));
        summary = summary.child(roll(out, "run-init-roll", &label, link));
    }
    let color = if values.speed.is_some() {
        c.participant.changed
    } else {
        c.text
    };
    let speed = values.speed.clone();
    if let Some(speed) = speed.or_else(|| creature::detail(entry, "movement_text")) {
        let parts = speed.split(',').map(|part| {
            let words = part.trim().replace(' ', "\u{a0}");
            kit::text(Type::Strong, color, words)
        });
        summary = summary.child(
            kit::h_flex()
                .flex_wrap()
                .gap_x(XS)
                .child(kit::secondary_text("Speed"))
                .children(parts),
        );
    }
    let mut table = kit::flex_row().w_full().flex_wrap();
    let mut saves = kit::h_flex().flex_wrap().gap_x(S);
    for ability in ABILITIES {
        let Some(score) = stat(entry, ability) else {
            continue;
        };
        let name = dice_text::ability(ability).unwrap_or(ability);
        let cell = div().w(gpui::relative(1. / 3.)).min_w(px(92.));
        table = table.child(cell.child(ability_check(out, ability, name, score)));
        if let Some(save) = stat(entry, &format!("save_{ability}")) {
            let label = format!("{} {}", ability[..3].to_uppercase(), signed(save));
            let link = RollLink::d20(D20::Save, save, name);
            saves = saves.child(roll(out, &format!("save-{ability}"), &label, link));
        }
    }
    let printed: Vec<_> = creature::vital_rows(entry)
        .into_iter()
        .map(|(label, value)| match label {
            "ARMOR CLASS" => format!("AC {value}"),
            "HIT POINTS" => format!("HP {value}"),
            _ => format!("Init {value}"),
        })
        .collect();
    out.push(summary);
    out.push(table);
    let details = kit::v_flex()
        .gap(XS)
        .child(saves)
        .children(stat_block::detail_rows(out, entry, false))
        .when(!printed.is_empty(), |details| {
            details.child(kit::fact::secondary_line("Printed", printed))
        });
    out.push(
        kit::QuietSection::new(out.child("secondary"), "Saves, skills and details")
            .default_open(true)
            .child(details),
    );
}

fn ability_check(
    out: &Out<'_>,
    ability: &'static str,
    name: &str,
    score: i64,
) -> gpui::Stateful<gpui::Div> {
    let c = colors();
    let bonus = (score - 10).div_euclid(2);
    let label = format!("{name} {}", signed(bonus));
    let link = RollLink::d20(D20::Check, bonus, name);
    let ctx = out.ctx.as_ref();
    let keyboard = out.keyboard(ability);
    let focus = keyboard.focus.clone();
    let shown = kit::h_flex()
        .id(out.child(ability))
        .relative()
        .children(kit::roll_link::result(ctx, &focus))
        .w_full()
        .h(Density::Read.control())
        .cursor_pointer()
        .rounded(theme::RADIUS_CONTROL)
        .hover(|s| s.bg(c.hover))
        .gap(px(6.0))
        .child(kit::text(Type::Label, c.muted, ability[..3].to_uppercase()))
        .child(kit::text(Type::Numeral, c.text, score.to_string()))
        .child(
            kit::text(Type::Strong, c.turn.current, signed(bonus))
                .border_b(theme::HAIRLINE_WIDTH)
                .border_color(c.accent),
        )
        .with_tooltip(rolls::hint(&link));
    let ask = rolls::Ask {
        intent: rolls::Intent::Number,
        ..rolls::Ask::action(ctx, &out.text.rolls, link, None)
    };
    let bound = kit::roll_link::bind(shown, out.child(ability), ask, Some(focus), ctx);
    kit::named_target(keyboard.on(bound, &label), gpui::Role::Button, label)
}

fn counter(out: &Out<'_>, source: &str) -> Option<AnyElement> {
    let card = out.view.combat.as_ref()?;
    let of_source =
        |c: &&Condition| matches!(c, Condition::Effect(e) if e.from.as_deref() == Some(source));
    let condition = card.counters.iter().find(of_source)?;
    let Some(Time::Uses { uses, left }) = condition.time() else {
        return None;
    };
    let name = condition.name();
    let button = |restore: bool, words: String, label: String| {
        let id = format!("counter-{source}-{restore}");
        let change = card.change.clone();
        let press = Change {
            condition: condition.clone(),
            restore,
        };
        out.keyboard(&id)
            .button(kit::Button::quiet(out.child(id), words), &label)
            .density(Density::Read)
            .hint(label)
            .on_click(move |_, window, cx| change(&press, window, cx))
    };
    let pips = (0..uses.min(9)).map(|i| if i < left { "●" } else { "○" });
    let label = if left == 0 {
        format!("{name} · all {uses} spent")
    } else {
        format!("Spend {name} · {left} of {uses} left")
    };
    let spend = button(false, pips.collect(), label)
        .reserve_label("●".repeat(uses.min(9) as usize))
        .blocked((left == 0).then_some("All uses spent."));
    let restore = button(true, String::new(), format!("Restore {name}"))
        .icon(icons::REFRESH)
        .blocked((left == uses).then_some("All uses available."));
    let row = kit::h_flex().gap(XS).child(spend).child(restore);
    Some(row.into_any_element())
}

pub(super) fn paragraph(out: &mut Out<'_>, prose: &SharedString) -> bool {
    let plain = prose.replace('*', "");
    section(out, &plain);
    if crate::library::spells::spellcasting(&plain)
        && let Some(entry) = out.text.entry.as_ref()
    {
        section(out, "Spellcasting");
        let caster = crate::library::spells::caster(entry, &plain);
        let ability = plain
            .split_once(" as the spellcasting ability")
            .and_then(|(before, _)| dice_text::ability(before.split_whitespace().last()?));
        let mut title = "Spellcasting".to_owned();
        if let Some(ability) = ability {
            title.push_str(&format!(" · {ability}"));
        }
        if let Some(dc) = caster.dc {
            title.push_str(&format!(" · Save DC {dc}"));
        }
        let id = out.next_id("spellcasting");
        let printed = kit::Markdown::new(parts::child(&id, "printed"), prose.clone());
        let printed = out.document_of(printed);
        out.push(kit::QuietSection::new(id, title).child(printed));
        return true;
    }
    let of_action = |condition: &Condition| {
        let Condition::Effect(effect) = condition else {
            return None;
        };
        let from = effect.from.clone().filter(|f| f.starts_with("action "))?;
        let rest = plain.strip_prefix(&effect.name)?;
        rest.starts_with(" (").then_some(from)
    };
    let source = if plain.starts_with("Legendary Action Uses:") {
        Some("legendary".to_owned())
    } else {
        let card = out.view.combat.as_ref();
        card.and_then(|card| card.counters.iter().find_map(of_action))
    };
    if let Some(control) = source.and_then(|source| counter(out, &source)) {
        out.push(control);
    }
    if let Some(title) = plain.strip_prefix("### ") {
        out.push(kit::text::stat_heading(title.to_owned()).pt(XS));
        return true;
    }
    false
}

pub(super) fn actions(out: &mut Out<'_>, tiles: &stat_block::Actions) {
    let Some(ctx) = out.ctx.clone() else { return };
    let c = colors();
    for ((_, chip), view) in tiles.iter().zip(plain::roll_tiles(&ctx, tiles)) {
        let id = out.next_id("action");
        let name = view.name;
        paragraph(out, &chip.text.clone().into());
        let source = &out.text.rolls;
        let ask = rolls::Ask::action(Some(&ctx), source, chip.link.clone(), chip.spell_occurrence);
        let style = kit::action_tile::appearance(view.armed);
        let row = kit::h_flex()
            .id(id.clone())
            .w_full()
            .min_h(Density::Read.control())
            .flex_wrap()
            .gap_x(S)
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .when(view.armed, kit::selected_look)
            .child(kit::icon(view.icon, Type::Body, style.icon))
            .child(kit::text(style.title, c.text, name.clone()))
            .children(view.keys.map(kit::secondary_text))
            .with_tooltip(format!("{}\n{}", chip.text, view.tip.join("\n")));
        let row = kit::roll_link::bind(row, id.clone(), ask, None, Some(&ctx));
        let row = out.keyboard(&id.to_string()).on(row, &name);
        out.push(kit::named_target(row, gpui::Role::Button, name.clone()));
        let Some(card) = &out.view.combat else { return };
        let text = card
            .state
            .borrow_mut()
            .prose
            .entry(chip.text.clone())
            .or_insert_with(|| action_text(&ctx, chip, &name))
            .clone();
        let id = out.next_id("action-text");
        let words = out.document_of(kit::Markdown::new(id, text).compact());
        out.items.push(words);
    }
}

fn damage_link(name: &str, part: &DamagePart) -> RollLink {
    let mut part = part.clone();
    part.when = None;
    part.dice = part.dice.replace('−', "-");
    RollLink::Damage {
        label: name.to_owned(),
        parts: vec![part],
    }
}

pub(super) fn action_text(
    ctx: &crate::state_context::StateContext,
    chip: &Chip,
    name: &str,
) -> SharedString {
    let mut prose = String::new();
    let (mut end, mut part) = (0, 0);
    for span in dice_text::find(&chip.text, name) {
        if span.range.start < end {
            continue;
        }
        prose.push_str(&chip.text[end..span.range.start]);
        let shown = &chip.text[span.range.clone()];
        end = span.range.end;
        if matches!(span.link, RollLink::SaveDc { .. }) {
            prose.push_str(shown);
            if span.link != chip.link {
                let choose = span.link.markdown("Choose a target");
                prose.push_str(&format!(" ({choose})"));
            }
            continue;
        }
        let (link, words) = match plain::adjusted(ctx, &span.link) {
            RollLink::D20 { bonus, .. } => (RollLink::d20(D20::Attack, bonus, name), signed(bonus)),
            RollLink::Damage { parts, .. } if !parts.is_empty() => {
                let at = part % parts.len();
                part = at + 1;
                let printed = matches!(&span.link, RollLink::Damage { parts: printed, .. }
                    if printed[at] == parts[at]);
                let words = if printed {
                    shown.to_owned()
                } else {
                    parts[at].dice.replace('−', "-")
                };
                (damage_link(name, &parts[at]), words)
            }
            _ => (span.link, shown.to_owned()),
        };
        prose.push_str(&link.markdown(&words.replace(' ', "\u{a0}")));
    }
    prose.push_str(&chip.text[end..]);
    let named = format!("{name}. ");
    prose
        .strip_prefix(&named)
        .unwrap_or(&prose)
        .to_owned()
        .into()
}

pub(super) fn spells(out: &mut Out<'_>, line: &SpellLine) {
    let Some(state) = out.view.combat.as_ref().map(|card| card.state.clone()) else {
        return;
    };
    let group = out.next_id("spell-line").to_string();
    let first = line.tiles.first().and_then(|tile| tile.occurrence);
    let shared = first.and_then(|at| counter(out, &format!("spells {}.{}", at.paragraph, at.line)));
    let mut grid = kit::flex_row().w_full().flex_wrap();
    let mut open = None;
    for (at, spell) in line.tiles.iter().enumerate() {
        let id = format!("{group}-{at}-{}", spell.printed);
        let expanded = state.borrow().open.as_ref() == Some(&id);
        let reveal = state
            .borrow_mut()
            .reveal
            .take_if(|key| *key == id)
            .is_some();
        let opener = spell_opener(out, &state, &id, spell, expanded);
        let mut choice = kit::h_flex()
            .items_center()
            .flex_wrap()
            .gap_x(XS)
            .w(gpui::relative(0.5))
            .min_w(px(146.))
            .child(opener);
        if let Some(at) = spell.occurrence {
            let source = format!("spells {}.{}.{}", at.paragraph, at.line, at.item);
            choice = choice.children(counter(out, &source));
        }
        if spell.cast_on_run() && out.ctx.is_some() {
            choice = choice.child(stat_block::cast(out, "Cast", &spell.name));
        }
        if expanded {
            open = Some((id, spell, reveal));
        } else if reveal {
            choice = choice.relative().child(kit::reveal::reveal(Align::Least));
        }
        grid = grid.child(choice);
    }
    let top = line.tiles.len() <= 2 && matches!(open, Some((_, _, true)));
    let title_top = top && shared.is_some() && !line.label.is_empty();
    if !line.label.is_empty() {
        let title = kit::h_flex()
            .gap(S)
            .pt(XS)
            .child(kit::text(Type::Group, colors().text, line.label.clone()))
            .children(shared);
        out.push(kit::reveal::revealed(
            title,
            title_top.then_some(Align::Top),
        ));
    }
    let align = (top && !title_top).then_some(Align::Top);
    out.push(kit::reveal::revealed(grid, align));
    if let Some((id, spell, reveal)) = open {
        let panel = expanded_spell(out, state, &id, spell);
        let align = (reveal && !top).then_some(Align::Least);
        out.push(kit::reveal::revealed(panel, align));
    }
}

fn spell_opener(
    out: &Out<'_>,
    state: &Rc<RefCell<Position>>,
    id: &str,
    spell: &SpellTile,
    expanded: bool,
) -> AnyElement {
    let c = colors();
    let raised = spell.cast_level.filter(|n| Some(*n) != spell.base_level);
    let name = match raised {
        Some(level) => format!("{} L{level}", spell.name),
        None => spell.name.clone(),
    };
    let trigger = out.child(id.to_owned());
    let close = out.control_focus(&format!("{id}-close"));
    let (state, key) = (state.clone(), id.to_owned());
    let color = if expanded { c.accent } else { c.text };
    let label = kit::h_flex()
        .gap(XS)
        .min_h(Density::Read.control())
        .id(trigger.clone())
        .aria_expanded(expanded)
        .rounded(theme::RADIUS_CONTROL)
        .cursor_pointer()
        .hover(|s| s.bg(c.hover))
        .child(
            kit::text(Type::Body, color, name.clone())
                .border_b(theme::HAIRLINE_WIDTH)
                .border_color(c.accent),
        )
        .when(spell.concentration, |label| {
            let color = c.participant.concentrating;
            label.child(kit::icon(icons::CONCENTRATING, Type::Small, color))
        })
        .on_click(move |_, window, cx| {
            kit::link_card::followed(window, cx);
            if !expanded && window.last_input_was_keyboard() {
                window.focus(&close, cx);
            }
            let mut state = state.borrow_mut();
            state.open = (!expanded).then(|| key.clone());
            state.reveal = state.open.clone();
            window.refresh();
        });
    let renamed = name != spell.name;
    let label = kit::named_target(label, gpui::Role::Button, name)
        .when(renamed, |label| kit::target(label, spell.name.clone()));
    let keys = out.keyboard(id);
    if expanded {
        return keys.on(label, &spell.name).into_any_element();
    }
    let preview = kit::spell::Preview::read(plain::spell_numbers(out.ctx.as_ref(), spell));
    let (name, display) = (spell.name.clone(), spell.display.clone());
    kit::action_tile::Tile::spell(trigger, label, name, display, preview)
        .tracked(keys.focus.clone(), |label| keys.on(label, &spell.name))
        .into_any_element()
}

fn expanded_spell(
    out: &Out<'_>,
    state: Rc<RefCell<Position>>,
    id: &str,
    spell: &SpellTile,
) -> gpui::Div {
    let c = colors();
    let name = &spell.name;
    let close = format!("{id}-close");
    let opener = out.control_focus(id);
    let key = id.to_owned();
    let close = out
        .keyboard(&close)
        .button(
            kit::Button::quiet(out.child(close), "Close"),
            &format!("Close {name}"),
        )
        .density(Density::Read)
        .on_click(move |_, window, cx| {
            let mut state = state.borrow_mut();
            state.open = None;
            state.reveal = Some(key.clone());
            window.focus(&opener, cx);
            window.refresh();
        });
    let title = kit::h_flex()
        .justify_between()
        .child(kit::text(Type::Heading, c.text, name.clone()))
        .child(close);
    let actions = (spell.chip.is_some() || !spell.extra_dice.is_empty()).then(|| {
        let second = spell.hit_or_miss.as_ref().map(|chip| {
            kit::v_flex()
                .gap(XS)
                .child(kit::text(Type::Group, c.text, "Hit or miss"))
                .child(spell_rolls(
                    out,
                    &format!("{id}-save"),
                    spell,
                    Some(chip),
                    true,
                ))
        });
        kit::v_flex()
            .gap(XS)
            .child(spell_rolls(out, id, spell, spell.chip.as_ref(), false))
            .children(second)
            .into_any_element()
    });
    kit::v_flex()
        .gap(XS)
        .p(S)
        .bg(c.hover)
        .border_l(theme::FOCUS_WIDTH)
        .border_color(c.accent)
        .child(title)
        .child(kit::spell::compact(
            out.child(format!("{id}-description")),
            &spell.display,
            kit::spell::Mode::Combat(actions),
        ))
        .child(out.link(
            format!("{id}-lookup"),
            format!("Open {name} in Lookup"),
            spell.open,
        ))
}

fn spell_rolls(
    out: &Out<'_>,
    id: &str,
    spell: &SpellTile,
    chip: Option<&Chip>,
    second: bool,
) -> gpui::Div {
    let name = &spell.name;
    let mut rolls = kit::h_flex().gap(XS).flex_wrap();
    let mut dice = Vec::new();
    let of_part = |part: &DamagePart| (part.dice.clone(), damage_link(name, part));
    if let Some((chip, ctx)) = chip.zip(out.ctx.clone()) {
        let adjusted = plain::adjusted(&ctx, &chip.link);
        let (entry, link, occurrence) =
            (out.text.rolls.clone(), chip.link.clone(), spell.occurrence);
        let action = if second || matches!(link, RollLink::SaveDc { .. }) {
            "Choose targets"
        } else {
            "Choose a target"
        };
        let when = if second { " on hit or miss" } else { "" };
        let key = format!("{id}-arm");
        let arm = out
            .keyboard(&key)
            .button(
                kit::Button::secondary(out.child(key), action),
                &format!("{action} for {name}{when}"),
            )
            .icon(icons::ARMED)
            .density(Density::Read)
            .hint(rolls::inline_hint(&adjusted))
            .on_click(move |_, window, _| {
                let keys = window.modifiers();
                let mut ask = plain::Ask::action(Some(&ctx), &entry, link.clone(), occurrence);
                ask.hold(keys.shift, keys.control || keys.platform);
                ask.send(&ctx);
                window.refresh();
            });
        rolls = kit::button::toolbar(arm).gap(XS).flex_wrap();
        match &adjusted {
            RollLink::SaveDc {
                ability,
                dc,
                damage,
                ..
            } => {
                let words = format!("DC {dc} {ability}");
                rolls = rolls.child(kit::text(Type::Strong, colors().text, words));
                dice.extend(damage.iter().map(of_part));
            }
            RollLink::D20 { bonus, damage, .. } => {
                let link = RollLink::d20(D20::Attack, *bonus, name);
                rolls = rolls.child(roll(out, &format!("{id}-attack"), &signed(*bonus), link));
                dice.extend(damage.iter().map(of_part));
            }
            _ => {}
        }
    }
    if !second && dice.is_empty() {
        dice.extend(spell.extra_dice.iter().cloned());
    }
    for (at, (expression, link)) in dice.into_iter().enumerate() {
        let kind = match &link {
            RollLink::Damage { parts, .. } => parts.first().and_then(|part| part.kind.clone()),
            _ => None,
        };
        let kind = kind.map(|kind| kit::text(Type::Body, colors().text, kind.to_lowercase()));
        let number = roll(out, &format!("{id}-roll-{at}"), &expression, link);
        rolls = rolls.child(kit::h_flex().child(number).children(kind));
    }
    rolls
}
