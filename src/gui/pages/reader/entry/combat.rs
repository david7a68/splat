//! Live controls in a creature's entry. The run owns combat values. Reading
//! state belongs to this window and this participant's starting snapshot.
use super::{Out, parts, stat_block};
use crate::encounter_run::{Condition, effect::Time};
use crate::gui::{icons, kit, theme};
use crate::library::{
    creature::{self, ABILITIES, DETAILS, stat},
    spells::{SpellLine, SpellTile},
    view::RunValues,
};
use crate::rolls::{self, Chip, plain};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle, Styled,
    Window, div, prelude::*, px,
};
use kit::WithTooltip;
use splat::content::{
    Entry,
    dice_text::{self, D20, RollLink},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use theme::{Density, S, Type, XS, colors};

#[derive(Default)]
pub(crate) struct Reading {
    owner: Option<(uuid::Uuid, String)>,
    revision: Option<super::Revision>,
    actions: Option<(Option<super::Revision>, bool)>,
    state: Rc<Position>,
}

#[derive(Default)]
struct Position {
    prose: RefCell<std::collections::HashMap<String, gpui::SharedString>>,
    anchors: RefCell<Vec<(&'static str, Pixels)>>,
    expanded: RefCell<Option<String>>,
    reveal: Cell<bool>,
    requested: Cell<Option<(&'static str, Pixels)>>,
}

pub(crate) struct Change {
    pub condition: Condition,
    pub restore: bool,
}
type OnChange = Rc<dyn Fn(&Change, &mut Window, &mut App)>;

pub(crate) struct Card {
    state: Rc<Position>,
    sections: Vec<&'static str>,
    counters: Vec<Condition>,
    change: OnChange,
}

impl Reading {
    pub(crate) fn select(&mut self, id: uuid::Uuid, key: &str, revision: super::Revision) {
        if self
            .owner
            .as_ref()
            .is_none_or(|(run, row)| *run != id || row != key)
        {
            self.owner = Some((id, key.to_owned()));
            self.state = Rc::default();
            self.actions = None;
        }
        // Roll text can change on each step. The headings belong to this participant's
        // starting snapshot. Hiding them for one frame changes the scroll limit.
        if self.revision.replace(revision) != Some(revision) {
            self.state.prose.borrow_mut().clear();
            self.actions = None;
        }
    }

    /// The action hint follows this snapshot and the index that resolves
    /// its spells. A frame with no change need not compare the entry text.
    pub(crate) fn has_actions(
        &mut self,
        index: Option<super::Revision>,
        read: impl FnOnce() -> bool,
    ) -> bool {
        if let Some((seen, actions)) = self.actions
            && seen == index
        {
            return actions;
        }
        let actions = read();
        self.actions = Some((index, actions));
        actions
    }
    pub(crate) fn card(
        &self,
        conditions: &[Condition],
        change: impl Fn(&Change, &mut Window, &mut App) + 'static,
    ) -> Card {
        Card {
            state: self.state.clone(),
            sections: Vec::new(),
            counters: conditions
                .iter()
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
        let anchors = self.state.anchors.borrow();
        if anchors.len() < 2 {
            return None;
        }
        let y = -scroll.offset().y;
        let mut active = anchors
            .iter()
            .rev()
            .find(|(_, top)| *top <= y + theme::M)
            .map_or("Stats", |(name, _)| *name);
        if y > px(0.) && y >= scroll.max_offset().y - theme::HAIRLINE_WIDTH {
            active = anchors.last()?.0;
        }
        if let Some((name, target)) = self.state.requested.get() {
            if (target - y).abs() < px(1.) {
                active = name;
            } else {
                self.state.requested.set(None);
            }
        }
        let links = std::iter::once(("Stats", px(0.)))
            .chain(anchors.iter().copied())
            .map(|(name, top)| {
                let scroll = scroll.clone();
                let state = self.state.clone();
                let button = button(name)
                    .density(Density::Read)
                    .on_click(move |_, window, _| {
                        let y = top.min(scroll.max_offset().y);
                        state.requested.set(Some((name, y)));
                        scroll.set_offset(gpui::point(px(0.0), -y));
                        window.refresh();
                    });
                kit::v_flex()
                    .child(button)
                    .child(
                        div()
                            .h(theme::FOCUS_WIDTH)
                            .w_full()
                            .when(active == name, |bar| {
                                #[cfg(test)]
                                let bar = kit::target(bar, format!("Active section: {name}"));
                                bar.bg(colors().turn.current)
                            }),
                    )
            });
        Some(
            kit::h_flex()
                .justify_between()
                .flex_wrap()
                .children(links)
                .into_any_element(),
        )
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
    let Some(card) = &mut out.combat else { return };
    if card.sections.contains(&name) {
        return;
    }
    card.sections.push(name);
    let state = card.state.clone();
    let Some(scroll) = out.jump.clone() else {
        return;
    };
    out.push(
        gpui::canvas(
            move |bounds, window, _| {
                let top = bounds.top() - scroll.bounds().top() - scroll.offset().y;
                let mut anchors = state.anchors.borrow_mut();
                let mut refresh = false;
                if let Some((_, old)) = anchors.iter_mut().find(|(n, _)| *n == name) {
                    if (*old - top).abs() > px(0.5) {
                        *old = top;
                        refresh = true;
                    }
                } else {
                    anchors.push((name, top));
                    refresh = true;
                }
                if refresh {
                    crate::gui::kit::refresh_next_frame(window);
                }
            },
            |_, _, _, _| {},
        )
        .h(px(0.))
        .w_full(),
    );
}

fn roll(out: &Out<'_>, id: &str, label: &str, link: RollLink) -> impl IntoElement + use<> {
    let ctx = out.ctx.clone();
    let entry = out.text.rolls.clone();
    let keyboard = out.keyboard(id);
    let focus = keyboard.focus.clone();
    let result = kit::roll_link::result(ctx.as_ref(), &focus);
    let button = keyboard
        .quiet(parts::child(&out.id, id.to_owned()), label)
        .density(Density::Read)
        .hint(rolls::hint(&link))
        .on_click(move |_, window, _| {
            if let Some(ctx) = &ctx {
                kit::roll_link::pressed(ctx, &focus);
                let m = window.modifiers();
                rolls::ask_pressed(ctx, &entry, &link, m.shift, m.control || m.platform);
                window.refresh();
            }
        });
    div().relative().child(button).children(result)
}

pub(super) fn head(out: &mut Out<'_>, entry: &Entry, values: &RunValues) {
    let c = colors();
    let mut summary = kit::h_flex()
        .flex_wrap()
        .justify_between()
        .gap_x(S)
        .child(kit::text(
            Type::Strong,
            c.text,
            format!(
                "AC {}",
                values
                    .armor_class
                    .map_or_else(|| "—".into(), |n| n.to_string())
            ),
        ));
    if let Some(bonus) = values.initiative {
        summary = summary.child(roll(
            out,
            "run-init-roll",
            &format!("Init {}", crate::design::signed(bonus)),
            RollLink::d20(D20::Check, bonus, "Initiative"),
        ));
    }
    let movement = creature::detail(entry, "movement_text");
    if let Some(speed) = values.speed.as_ref().or(movement.as_ref()) {
        summary = summary.child(
            kit::h_flex()
                .flex_wrap()
                .gap_x(XS)
                .child(kit::secondary_text("Speed"))
                .children(speed.split(',').map(|part| {
                    kit::text(
                        Type::Strong,
                        if values.speed.is_some() {
                            c.participant.changed
                        } else {
                            c.text
                        },
                        part.trim().replace(' ', "\u{a0}"),
                    )
                })),
        );
    }
    out.push(summary);
    let mut table = kit::flex_row().w_full().flex_wrap();
    let mut details = kit::v_flex().gap(XS);
    let mut saves = kit::h_flex().flex_wrap().gap_x(S);
    for ability in ABILITIES {
        let Some(score) = stat(entry, ability) else {
            continue;
        };
        let bonus = (score - 10).div_euclid(2);
        let name = dice_text::ability(ability).unwrap_or(ability);
        let short = ability[..3].to_uppercase();
        let label = format!("{name} {}", crate::design::signed(bonus));
        let ctx = out.ctx.clone();
        let press = RollLink::d20(D20::Check, bonus, name);
        let source = out.text.rolls.clone();
        let keyboard = out.keyboard(ability);
        let focus = keyboard.focus.clone();
        let target = kit::h_flex()
            .id(parts::child(&out.id, ability))
            .relative()
            .children(kit::roll_link::result(ctx.as_ref(), &focus))
            .w_full()
            .h(Density::Read.control())
            .cursor_pointer()
            .rounded(theme::RADIUS_CONTROL)
            .hover(|s| s.bg(c.hover))
            .gap(px(6.0))
            .child(kit::text(Type::Label, c.muted, short.clone()))
            .child(kit::text(Type::Numeral, c.text, score.to_string()))
            .child(
                kit::text(Type::Strong, c.turn.current, crate::design::signed(bonus))
                    .border_b(theme::HAIRLINE_WIDTH)
                    .border_color(colors().accent),
            )
            .with_tooltip(rolls::hint(&press))
            .on_click(move |_, window, _| {
                if let Some(ctx) = &ctx {
                    kit::roll_link::pressed(ctx, &focus);
                    let m = window.modifiers();
                    rolls::ask_pressed(ctx, &source, &press, m.shift, m.control || m.platform);
                    window.refresh();
                }
            });
        let target = keyboard.on(target, &label);
        table = table.child(
            div()
                .w(gpui::relative(1. / 3.))
                .min_w(px(92.))
                .child(kit::named_target(target, gpui::Role::Button, label)),
        );
        if let Some(save) = stat(entry, &format!("save_{ability}")) {
            saves = saves.child(roll(
                out,
                &format!("save-{ability}"),
                &format!("{short} {}", crate::design::signed(save)),
                RollLink::d20(D20::Save, save, name),
            ));
        }
    }
    out.push(table);
    details = details.child(saves);
    for (key, label) in DETAILS {
        if let Some(text) = creature::detail(entry, key).filter(|text| !text.is_empty()) {
            if label == "Speed" && values.speed.is_none() {
                continue;
            }
            if label == "Skills" {
                details = details.child(stat_block::skills_detail(out, &text));
            } else {
                details = details.child(parts::stat_detail(label, text, c.text, out.window));
            }
        }
    }
    let printed = creature::vital_rows(entry);
    if !printed.is_empty() {
        let facts = printed.into_iter().map(|(label, value)| {
            let short = match label {
                "ARMOR CLASS" => "AC",
                "HIT POINTS" => "HP",
                "INITIATIVE" => "Init",
                other => other,
            };
            format!("{short} {value}")
        });
        details = details.child(kit::fact::secondary_line("Printed", facts));
    }
    out.push(
        kit::QuietSection::new(
            parts::child(&out.id, "secondary"),
            "Saves, skills and details",
        )
        .default_open(true)
        .child(details),
    );
}

fn counter(out: &Out<'_>, source: &str) -> Option<AnyElement> {
    let card = out.combat.as_ref()?;
    let condition = card
        .counters
        .iter()
        .find(|c| matches!(c,Condition::Effect(e) if e.from.as_deref()==Some(source)))?;
    let Some(Time::Uses { uses, left }) = condition.time() else {
        return None;
    };
    let name = condition.name();
    let button = |restore: bool, words: &str, label: String| {
        let id = format!("counter-{source}-{restore}");
        let change = card.change.clone();
        let press = Change {
            condition: condition.clone(),
            restore,
        };
        out.keyboard(&id)
            .quiet_named(parts::child(&out.id, id), words, &label)
            .density(Density::Read)
            .hint(label)
            .on_click(move |_, w, cx| change(&press, w, cx))
    };
    // A second press on an empty allowance must never restore it by accident.
    // Keep both targets the same size as the pips empty and fill.
    let pips = (0..uses.min(9))
        .map(|i| if i < left { "●" } else { "○" })
        .collect::<String>();
    let label = if left == 0 {
        format!("{name} · all {uses} spent")
    } else {
        format!("Spend {name} · {left} of {uses} left")
    };
    let row = kit::h_flex()
        .gap(XS)
        .child(
            button(false, &pips, label)
                .reserve_label("●".repeat(uses.min(9) as usize))
                .blocked((left == 0).then_some("All uses spent.")),
        )
        .child(
            button(true, "", format!("Restore {name}"))
                .icon(icons::REFRESH)
                .blocked((left == uses).then_some("All uses available.")),
        );
    Some(row.into_any_element())
}

pub(super) fn paragraph(out: &mut Out<'_>, prose: &gpui::SharedString) -> bool {
    let plain = prose.replace('*', "");
    section(out, &plain);
    if crate::library::spells::spellcasting(&plain) {
        section(out, "Spellcasting");
        if let Some(entry) = out.text.entry.as_ref() {
            let caster = crate::library::spells::caster(entry, &plain);
            let ability = plain
                .split_once(" as the spellcasting ability")
                .and_then(|(before, _)| before.split_whitespace().last())
                .and_then(dice_text::ability);
            let facts = [
                ability.map(str::to_owned),
                caster.dc.map(|dc| format!("Save DC {dc}")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let id = out.next_id("spellcasting");
            let title = if facts.is_empty() {
                "Spellcasting".to_owned()
            } else {
                format!("Spellcasting · {facts}")
            };
            out.push(
                kit::QuietSection::new(id.clone(), title)
                    .child(out.markdown(parts::child(&id, "printed"), prose)),
            );
            return true;
        }
    }
    let source = if plain.starts_with("Legendary Action Uses:") {
        Some("legendary".into())
    } else {
        out.combat.as_ref().and_then(|card| {
            card.counters.iter().find_map(|condition| {
                let Condition::Effect(effect) = condition else {
                    return None;
                };
                let from = effect.from.as_ref()?.strip_prefix("action ")?;
                plain
                    .strip_prefix(&effect.name)?
                    .starts_with(" (")
                    .then(|| format!("action {from}"))
            })
        })
    };
    if let Some(source) = source
        && let Some(control) = counter(out, &source)
    {
        out.push(control);
    }
    if let Some(title) = plain.strip_prefix("### ") {
        out.push(kit::text::stat_heading(title.to_owned()).pt(XS));
        return true;
    }
    false
}

pub(super) fn actions(out: &mut Out<'_>, tiles: &[(Option<usize>, Chip)]) {
    let Some(ctx) = out.ctx.clone() else { return };
    let views = plain::roll_tiles(&ctx, tiles);
    for ((_, chip), view) in tiles.iter().zip(views) {
        let id = out.next_id("action");
        let name = view.name;
        paragraph(out, &chip.text.clone().into());
        let entry = out.text.rolls.clone();
        let pressed = chip.link.clone();
        let host = ctx.clone();
        let c = colors();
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
            .with_tooltip(view.tip.join("\n"))
            .on_click(move |_, window, _| {
                let keys = window.modifiers();
                plain::ask_pressed_at(
                    &host,
                    &entry,
                    &pressed,
                    None,
                    keys.shift,
                    keys.control || keys.platform,
                );
                window.refresh();
            });
        let row = out.keyboard(&id.to_string()).on(row, &name);
        out.push(kit::named_target(row, gpui::Role::Button, name.clone()));
        let text = out
            .combat
            .as_ref()
            .unwrap()
            .state
            .prose
            .borrow_mut()
            .entry(chip.text.clone())
            .or_insert_with(|| action_text(&ctx, chip, &name))
            .clone();
        let id = out.next_id("action-text");
        out.push_prose(out.document_of(kit::Markdown::new(id, text).compact()));
    }
}

/// One printed damage group, rolled independently of targeting. Its own
/// press chooses this variant even when it is conditional in an attack.
fn damage_link(name: &str, part: &dice_text::DamagePart) -> RollLink {
    let mut part = part.clone();
    part.when = None;
    part.dice = part.dice.replace('−', "-");
    RollLink::Damage {
        label: name.to_owned(),
        parts: vec![part],
    }
}

/// Damage links in the source carry the whole sentence. Each underlined
/// expression in combat rolls only its part, with the actor's changes.
fn action_text(
    ctx: &crate::state_context::StateContext,
    chip: &Chip,
    name: &str,
) -> gpui::SharedString {
    let mut prose = String::new();
    let mut end = 0;
    let mut part = 0;
    for span in dice_text::find(&chip.text, name) {
        if span.range.start < end {
            continue;
        }
        prose.push_str(&chip.text[end..span.range.start]);
        let shown = &chip.text[span.range.clone()];
        end = span.range.end;
        let adjusted = plain::adjusted(ctx, &span.link);
        let (link, words) = match adjusted {
            RollLink::D20 { bonus, .. } => (
                RollLink::d20(D20::Attack, bonus, name),
                crate::design::signed(bonus),
            ),
            RollLink::Damage { parts, .. } if !parts.is_empty() => {
                let at = part % parts.len();
                part = (at + 1) % parts.len();
                let dice = parts[at].dice.replace('−', "-");
                let words = if matches!(span.link,RollLink::Damage{parts:ref printed,..} if printed[at]==parts[at])
                {
                    shown.to_owned()
                } else {
                    dice.clone()
                };
                (damage_link(name, &parts[at]), words)
            }
            _ => (span.link, shown.to_owned()),
        };
        prose.push_str(&link.markdown(&words.replace(' ', "\u{a0}")));
    }
    prose.push_str(&chip.text[end..]);
    prose
        .strip_prefix(&format!("{name}. "))
        .unwrap_or(&prose)
        .to_owned()
        .into()
}

/// A spell is identified by its place in the printed list. The same spell
/// can have two different allowances or cast levels in a single stat block.
pub(super) fn spells(out: &mut Out<'_>, line: &SpellLine) {
    let state = out.combat.as_ref().unwrap().state.clone();
    let group = out.next_id("spell-line").to_string();
    let mut title = kit::h_flex().gap(S).pt(XS).child(kit::text(
        Type::Group,
        colors().text,
        line.label.clone(),
    ));
    if let Some(place) = line.tiles.first().and_then(|t| t.occurrence) {
        title = title.children(counter(
            out,
            &format!("spells {}.{}", place.paragraph, place.line),
        ));
    }
    if !line.label.is_empty() {
        out.push(title);
    }
    let mut grid = kit::flex_row().w_full().flex_wrap();
    let mut open = None;
    for (i, spell) in line.tiles.iter().enumerate() {
        let id = format!("{group}-{i}-{}", spell.printed);
        let expanded = state.expanded.borrow().as_ref() == Some(&id);
        let key = id.clone();
        let position = state.clone();
        let mut name = spell.name.clone();
        if let Some(level) = spell
            .cast_level
            .filter(|level| Some(*level) != spell.base_level)
        {
            name.push_str(&format!(" L{level}"));
        }
        let label = kit::h_flex()
            .gap(XS)
            .min_h(Density::Read.control())
            .id(parts::child(&out.id, id.clone()))
            .role(gpui::Role::Button)
            .aria_label(name.clone())
            .aria_expanded(expanded)
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|s| s.bg(colors().hover))
            .child(
                kit::text(
                    Type::Body,
                    if expanded {
                        colors().accent
                    } else {
                        colors().text
                    },
                    name,
                )
                .border_b(theme::HAIRLINE_WIDTH)
                .border_color(colors().accent),
            )
            .when(spell.concentration, |el| {
                el.child(kit::icon(
                    icons::CONCENTRATING,
                    Type::Small,
                    colors().participant.concentrating,
                ))
            })
            .with_tooltip(format!("{} · {}", spell.printed, spell.facts))
            .on_click(move |_, window, _| {
                position.expanded.replace((!expanded).then(|| key.clone()));
                position.reveal.set(!expanded);
                window.refresh();
            });
        let label = kit::target(out.keyboard(&id).on(label, &spell.name), spell.name.clone());
        let mut choice = kit::h_flex()
            .items_center()
            .flex_wrap()
            .gap_x(XS)
            .w(gpui::relative(0.5))
            .min_w(px(146.))
            .child(label);
        if let Some(at) = spell.occurrence {
            choice = choice.children(counter(
                out,
                &format!("spells {}.{}.{}", at.paragraph, at.line, at.item),
            ));
        }
        if spell.cast_on_run()
            && let Some(ctx) = out.ctx.clone()
        {
            let name = spell.name.clone();
            let cast = format!("cast-{group}-{i}");
            choice = choice.child(
                out.keyboard(&cast)
                    .quiet_named(parts::child(&out.id, cast), "Cast", &format!("Cast {name}"))
                    .density(Density::Read)
                    .hint(format!("Mark concentration on {name}"))
                    .on_click(move |_, window, _| {
                        rolls::ask_cast(&ctx, &name);
                        window.refresh();
                    }),
            );
        }
        grid = grid.child(choice);
        if expanded {
            open = Some((id, spell));
        }
    }
    let reveal = open.is_some() && state.reveal.take();
    out.push(kit::reveal::revealed(
        grid,
        reveal.then_some(kit::reveal::Align::Top),
    ));
    if let Some((id, spell)) = open {
        expanded_spell(out, &id, spell);
    }
}

fn expanded_spell(out: &mut Out<'_>, id: &str, spell: &SpellTile) {
    let name = &spell.name;
    let state = out.combat.as_ref().unwrap().state.clone();
    let close = format!("{id}-close");
    let mut panel = kit::v_flex()
        .gap(XS)
        .p(S)
        .bg(colors().hover)
        .border_l(theme::FOCUS_WIDTH)
        .border_color(colors().accent)
        .child(
            kit::h_flex()
                .justify_between()
                .child(kit::text(
                    Type::Heading,
                    colors().text,
                    spell.printed.clone(),
                ))
                .child(
                    out.keyboard(&close)
                        .quiet_named(
                            parts::child(&out.id, close),
                            "Close",
                            &format!("Close {name}"),
                        )
                        .density(Density::Read)
                        .on_click(move |_, window, _| {
                            state.expanded.replace(None);
                            window.refresh();
                        }),
                ),
        )
        .child(kit::secondary_text(spell.facts.clone()));
    let mut rolls = kit::h_flex().gap(XS).flex_wrap();
    let mut dice = Vec::new();
    if let Some(chip) = &spell.chip
        && let Some(ctx) = out.ctx.clone()
    {
        let adjusted = plain::adjusted(&ctx, &chip.link);
        let label = match &adjusted {
            RollLink::D20 { bonus, .. } => format!("{name} {}", crate::design::signed(*bonus)),
            _ => chip.label.clone(),
        };
        let link = chip.link.clone();
        let occurrence = chip.spell_occurrence;
        let entry = out.text.rolls.clone();
        let key = format!("{id}-arm");

        rolls = kit::button::toolbar(
            out.keyboard(&key)
                .quiet(parts::child(&out.id, key), &label)
                .density(Density::Read)
                .hint(rolls::hint(&adjusted))
                .on_click(move |_, window, _| {
                    let keys = window.modifiers();
                    plain::ask_pressed_at(
                        &ctx,
                        &entry,
                        &link,
                        occurrence,
                        keys.shift,
                        keys.control || keys.platform,
                    );
                    window.refresh();
                }),
        )
        .gap(XS)
        .flex_wrap();
        match &adjusted {
            RollLink::SaveDc {
                ability, damage, ..
            } => {
                rolls = rolls.child(kit::secondary_text(format!("{ability} save")));
                dice.extend(
                    damage
                        .iter()
                        .map(|part| (part.dice.clone(), damage_link(name, part))),
                );
            }
            RollLink::D20 { bonus, damage, .. } => {
                rolls = rolls.child(roll(
                    out,
                    &format!("{id}-attack"),
                    &crate::design::signed(*bonus),
                    RollLink::d20(D20::Attack, *bonus, name),
                ));
                dice.extend(
                    damage
                        .iter()
                        .map(|part| (part.dice.clone(), damage_link(name, part))),
                );
            }
            _ => {}
        }
    }
    if dice.is_empty()
        && spell.base_level == spell.cast_level
        && spell.base_level.is_some_and(|level| level > 0)
    {
        let base = spell
            .text
            .split("Using a Higher-Level Spell Slot.")
            .next()
            .unwrap_or_default();
        for span in dice_text::find(base, name) {
            if let RollLink::Dice {
                dice: expression, ..
            } = &span.link
            {
                dice.push((expression.clone(), span.link));
            }
        }
    }
    for (at, (expression, link)) in dice.into_iter().enumerate() {
        rolls = rolls.child(roll(out, &format!("{id}-roll-{at}"), &expression, link));
    }
    panel = panel.child(rolls);
    if spell.cast_level != spell.base_level
        && let Some(level) = spell.base_level
    {
        panel = panel.child(kit::secondary_text(format!(
            "Printed rules · Level {level}"
        )));
    }
    panel = panel
        .child(kit::body_text(spell.text.clone()))
        .child(kit::secondary_text(spell.details.clone()))
        .child(out.link(
            format!("{id}-lookup"),
            format!("Open {name} in Lookup"),
            spell.open,
        ));
    out.push(panel);
}
