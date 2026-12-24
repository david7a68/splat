//! Live controls in a creature's entry. The run owns the values; what is open and where the
//! sections are belong to this window and this participant's row.
use super::{Out, parts, stat_block};
use crate::design::memo::{Memo, Revision};
use crate::design::signed;
use crate::encounter_run::{Condition, effect::Time};
use crate::gui::{icons, kit, theme};
use crate::library::creature;
use crate::library::spells::{SpellLine, SpellTile};
use crate::rolls::{self, Chip, plain};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::reveal::Align;
use splat::content::Entry;
use splat::content::dice_text::{self, D20, DamagePart, RollLink};
use std::cell::RefCell;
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
    anchors: Vec<(&'static str, Pixels)>,
    open: Option<String>,
    reveal: Option<String>,
    /// The card opens at its actions, one time.
    at_actions: bool,
}

pub(crate) struct Change {
    pub condition: Condition,
    pub restore: bool,
}

type OnChange = Rc<dyn Fn(&Change, &mut Window, &mut App)>;

pub(crate) struct Card {
    state: Rc<RefCell<Position>>,
    sections: Vec<&'static str>,
    /// With each: this turn rolled its recharge.
    counters: Vec<(Condition, bool)>,
    change: OnChange,
}

impl Reading {
    pub(crate) fn select(&mut self, run: uuid::Uuid, key: &str, revision: Revision) {
        let row = Some((run, key.to_owned()));
        if self.row != row {
            self.row = row;
            self.state = Rc::default();
        }
        self.revision = Some(revision);
    }

    pub(crate) fn open_at_actions(&self) {
        self.state.borrow_mut().at_actions = true;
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
        rolled: impl Fn(&Condition) -> bool,
        change: impl Fn(&Change, &mut Window, &mut App) + 'static,
    ) -> Card {
        let counters = conditions.iter();
        Card {
            state: self.state.clone(),
            sections: Vec::new(),
            counters: counters
                .filter(|c| matches!(c.time(), Some(Time::Uses { .. } | Time::Recharge { .. })))
                .map(|c| (c.clone(), rolled(c)))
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
                .flex_none()
                .child(jump)
                .child(bar.when(active == Some(name), |bar| {
                    kit::target(bar, format!("Active section: {name}")).bg(colors().turn.current)
                }))
        });
        let row = kit::h_flex().gap_x(XS).flex_wrap();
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
    let opens = name == "Actions" && std::mem::take(&mut state.borrow_mut().at_actions);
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
    let place = gpui::canvas(measure, |_, (), _, _| {}).h(px(0.)).w_full();
    out.push(kit::reveal::revealed(place, opens.then_some(Align::Top)));
}

fn roll(out: &Out<'_>, id: &str, label: &str, link: RollLink) -> gpui::Stateful<gpui::Div> {
    let keyboard = out.keyboard(id);
    let source = out.text.rolls.clone();
    let id = out.child(id.to_owned());
    let number = kit::RollNumber::new(id, label.to_owned(), Type::Body, link, source)
        .tracked(&keyboard.focus, keyboard.ring, out.ctx.as_ref())
        .h(Density::Read.control())
        .min_w(Density::Read.control())
        .px(S);
    kit::target(keyboard.on(number, label), label.to_owned())
}

pub(super) fn head(out: &mut Out<'_>, entry: &Entry) {
    let Some(values) = &out.view.values else {
        return;
    };
    let initiative = values.initiative.map(|bonus| {
        let link = RollLink::d20(D20::Check, bonus, "Initiative");
        let label = format!("Init {}", signed(bonus));
        kit::h_flex().child(roll(out, "run-init-roll", &label, link))
    });
    let printed: Vec<_> = creature::vital_rows(entry)
        .into_iter()
        .map(|(label, value)| match label {
            "ARMOR CLASS" => format!("AC {value}"),
            "HIT POINTS" => format!("HP {value}"),
            _ => format!("Init {value}"),
        })
        .collect();
    out.items.extend(stat_block::abilities(out, entry));
    let details = kit::v_flex()
        .gap(XS)
        .children(initiative)
        .children(stat_block::detail_rows(out, entry, false))
        .when(!printed.is_empty(), |details| {
            details.child(kit::fact::secondary_line("Printed", printed))
        });
    out.push(
        kit::QuietSection::new(out.child("secondary"), "Skills and details")
            .open(true)
            .child(details),
    );
}

fn counter(out: &Out<'_>, source: &str) -> Option<AnyElement> {
    let card = out.view.combat.as_ref()?;
    let of_source = |(c, _): &&(Condition, bool)| matches!(c, Condition::Effect(e) if e.from.as_deref() == Some(source));
    let (condition, rolled) = card.counters.iter().find(of_source)?;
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
    let row = |spend: kit::Button, restore: kit::Button| {
        let row = kit::h_flex().gap(XS).child(spend).child(restore);
        Some(row.into_any_element())
    };
    let (uses, left) = match condition.time()? {
        Time::Uses { uses, left } => (uses, left),
        Time::Recharge { spent, .. } => {
            let (words, label) = match (spent, *rolled) {
                (true, true) => ("Still spent", format!("{name} is still spent")),
                (true, false) => ("Spent", format!("{name} is spent")),
                (false, true) => ("Recharged", format!("{name} recharged: mark it spent")),
                (false, false) => ("Ready", format!("Mark {name} spent")),
            };
            let spend = button(false, words.to_owned(), label)
                .reserve_label("Recharged")
                .blocked(spent.then_some("It rolls at the start of the turn."));
            let restore = button(true, String::new(), format!("Mark {name} ready"))
                .icon(icons::REFRESH)
                .blocked((!spent).then_some("It is ready."));
            return row(spend, restore);
        }
        _ => return None,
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
    row(spend, restore)
}

/// The uses or the recharge of the action that this paragraph prints.
pub(super) fn counter_of(out: &Out<'_>, prose: &str) -> Option<AnyElement> {
    let plain = prose.replace('*', "");
    let of_action = |(condition, _): &(Condition, bool)| {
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
    source.and_then(|source| counter(out, &source))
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
    if let Some(title) = plain.strip_prefix("### ") {
        out.push(kit::text::stat_heading(title.to_owned()).pt(XS));
        return true;
    }
    false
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
            kit::link_card::escape(window, cx);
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
            actions,
            Some(&|rules| out.spell_rules(rules, spell)),
        ))
        .child(
            out.link(
                format!("{id}-lookup"),
                format!("Open {name} in Lookup"),
                spell.open,
            )
            .act(),
        )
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
    let of_part = |part: &DamagePart| (part.dice.clone(), RollLink::damage(name, part));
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
