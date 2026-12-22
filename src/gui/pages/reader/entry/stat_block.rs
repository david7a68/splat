//! A creature's stat block: identity, vitals, the ability table with
//! its dice cells, the detail rows, then the rules prose with its actions as tiles and its
use super::parts::{self, detail_row, heavy_rule, identity, item, stat_detail};
use super::tiles;
use super::{Out, SpellLinks};
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::kit::action_tile::{self, Press};
use crate::gui::theme::{L, S, Type, TypeExt, XL, XS, colors};
use crate::library::creature::{self, ABILITIES, ABILITY_CELLS, DETAILS, SAVE_CELL, stat, value};
use crate::library::presentation::ReadingSection;
use crate::library::view::RunValues;
use crate::rolls::{self, plain};
use gpui::{AnyElement, IntoElement, ParentElement, Pixels, Styled, div, prelude::*, px};
use splat::content::Entry;
use splat::content::dice_text::{self, D20, RollLink};

const ABILITY_ROW: Pixels = px(24.0);

pub(super) fn plan(
    entry: &Entry,
    sections: &[ReadingSection<'_>],
) -> Vec<(Option<gpui::SharedString>, Prose)> {
    sections
        .iter()
        .filter_map(|section| {
            let body = creature::section_prose(entry, section);
            let source = section.title == "Source text";
            if !source && body.trim().is_empty() {
                return None;
            }
            let heading =
                (!source && section.title != "Overview").then(|| section.title.clone().into());
            Some((heading, Prose::new(&entry.body, &body, true)))
        })
        .collect()
}

pub(super) fn show(
    out: &mut Out<'_>,
    sections: &[(Option<gpui::SharedString>, Prose)],
    values: Option<&RunValues>,
    spells: &mut SpellLinks<'_>,
) {
    out.push(kit::gap(S));
    for (heading, prose) in sections {
        if let Some(heading) = heading {
            if out.combat.is_some() {
                super::combat::section(out, heading);
            }
            out.heading(heading.clone());
        }
        draw_prose(out, prose, values, Some(spells));
    }
}

pub(super) struct Prose {
    steps: Vec<Step>,
}

enum Step {
    Tiles(Vec<(Option<usize>, crate::rolls::Chip)>),
    Paragraph {
        prose: gpui::SharedString,
        speed: Option<Vec<SpeedLine>>,
    },
    List {
        words: String,
        paragraph: String,
    },
    Casts(String),
    Reuse(String),
    Rest(String),
}

enum SpeedLine {
    Printed(String),
    Prose(gpui::SharedString),
}

impl Prose {
    pub(super) fn new(body: &str, text: &str, spells: bool) -> Self {
        let all = plain::actions_of(body);
        let here = plain::actions_of(text);
        let mut steps = Vec::new();
        let mut tiles: Vec<(Option<usize>, crate::rolls::Chip)> = Vec::new();
        let mut spellcasting: Option<String> = None;
        let flush = |steps: &mut Vec<Step>,
                     tiles: &mut Vec<(Option<usize>, crate::rolls::Chip)>| {
            if !tiles.is_empty() {
                steps.push(Step::Tiles(std::mem::take(tiles)));
            }
        };
        for (at, paragraph) in text
            .split("\n\n")
            .map(str::trim)
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
        {
            if let Some(mut group) = spellcasting.take() {
                if crate::library::spells::aside(paragraph) {
                    spellcasting = Some(group);
                    continue;
                }
                if splat::content::spell_list::lines(paragraph).is_some() {
                    let words = group.split("\n\n").next().unwrap_or_default().to_owned();
                    steps.push(if spells {
                        Step::List {
                            words,
                            paragraph: paragraph.to_owned(),
                        }
                    } else {
                        Step::Paragraph {
                            prose: super::prose_text(paragraph),
                            speed: None,
                        }
                    });
                    group.push_str("\n\n");
                    group.push_str(paragraph);
                    spellcasting = Some(group);
                    continue;
                }
                if spells {
                    steps.push(Step::Rest(group));
                }
            }
            if let Some((_, chip)) = here.iter().find(|(place, _)| *place == at) {
                tiles.push((plain::place_of(&all, chip), chip.clone()));
                continue;
            }
            flush(&mut steps, &mut tiles);
            let speed = paragraph
                .lines()
                .any(|line| line.starts_with("Speed "))
                .then(|| {
                    paragraph
                        .lines()
                        .map(|line| match line.strip_prefix("Speed ") {
                            Some(printed) => SpeedLine::Printed(printed.to_owned()),
                            None => SpeedLine::Prose(super::prose_text(line)),
                        })
                        .collect()
                });
            steps.push(Step::Paragraph {
                prose: super::prose_text(paragraph),
                speed,
            });
            if crate::library::spells::spellcasting(paragraph) {
                spellcasting = Some(paragraph.to_owned());
            } else if spells && crate::library::spells::cast_names(paragraph).is_some() {
                steps.push(Step::Casts(paragraph.to_owned()));
            } else if spells
                && let Some((_, rest)) = paragraph.split_once(" uses Spellcasting to cast ")
            {
                steps.push(Step::Reuse(
                    rest.split(". ")
                        .next()
                        .unwrap_or(rest)
                        .trim_end_matches('.')
                        .to_owned(),
                ));
            }
        }
        if let Some(group) = spellcasting
            && spells
        {
            steps.push(Step::Rest(group));
        }
        flush(&mut steps, &mut tiles);
        Self { steps }
    }
}

pub(super) fn draw_prose(
    out: &mut Out<'_>,
    prose: &Prose,
    values: Option<&RunValues>,
    mut spells: Option<&mut SpellLinks<'_>>,
) {
    for step in &prose.steps {
        match step {
            Step::Tiles(tiles) if out.combat.is_some() => super::combat::actions(out, tiles),
            Step::Tiles(tiles) => draw_tiles(out, tiles),
            Step::Paragraph { prose, speed } => {
                if out.combat.is_some() && super::combat::paragraph(out, prose) {
                    continue;
                }
                match (values.and_then(|values| values.speed.as_ref()), speed) {
                    (Some(run), Some(lines)) => {
                        for line in lines {
                            match line {
                                SpeedLine::Printed(printed) => changed_speed(out, printed, run),
                                SpeedLine::Prose(line) => out.prose(line),
                            }
                        }
                    }
                    _ => out.prose(prose),
                }
            }
            Step::List { words, paragraph } => {
                if let Some(spells) = spells.as_deref_mut() {
                    spells.list(out, words, paragraph);
                }
            }
            Step::Reuse(printed) => {
                if out.combat.is_some()
                    && let Some(spells) = spells.as_deref_mut()
                    && let Some(tile) = spells.resolved.listed(printed)
                {
                    let mut tile = tile.clone();
                    tile.occurrence = None;
                    super::combat::spells(
                        out,
                        &crate::library::spells::SpellLine {
                            label: String::new(),
                            tiles: vec![tile],
                            missing: Vec::new(),
                        },
                    );
                }
            }
            Step::Casts(paragraph) => {
                if let Some(spells) = spells.as_deref_mut() {
                    spells.casts(out, paragraph);
                }
            }
            Step::Rest(group) => {
                if let Some(spells) = spells.as_deref_mut() {
                    spells.rest(out, group);
                }
            }
        }
    }
}

fn draw_tiles(out: &mut Out<'_>, tiles: &[(Option<usize>, crate::rolls::Chip)]) {
    let views = out
        .ctx
        .as_ref()
        .map(|ctx| plain::roll_tiles(ctx, tiles))
        .unwrap_or_default();
    let presses: Vec<_> = views
        .into_iter()
        .zip(tiles.iter())
        .map(|(view, (_, chip))| {
            (
                view,
                Press {
                    link: chip.link.clone(),
                    occurrence: chip.spell_occurrence,
                },
            )
        })
        .collect();
    let chips: Vec<_> = tiles.iter().map(|(_, chip)| chip.clone()).collect();
    let id = out.next_id("tiles");
    let keys = (0..presses.len())
        .map(|at| out.keyboard(&format!("{id}-tile-{at}")))
        .collect();
    let row = tiles::tile_row(
        &id,
        out.ctx.as_ref(),
        &out.text.rolls,
        (presses, keys),
        &chips,
    );
    out.push(row);
}

fn changed_speed(out: &mut Out<'_>, printed: &str, speed: &str) {
    let preview = splat_content_ui::roster::change_preview(&splat::content::overrides::Row {
        label: "Speed",
        base: printed.into(),
        changed: speed.into(),
        by_hand: true,
        in_rolls: false,
    });
    let row = stat_detail("Speed", preview, colors().participant.changed, out.window);
    out.push(row);
}

fn cell(width: f32, text: &str, role: Type, color: gpui::Hsla) -> AnyElement {
    let numeric = text.starts_with(|c: char| c.is_ascii_digit() || "+\u{2212}\u{2014}".contains(c));
    div()
        .w(px(width))
        .h(ABILITY_ROW)
        .flex_none()
        .flex()
        .items_center()
        .when(numeric, |cell| cell.justify_end())
        .ty(role)
        .text_color(color)
        .whitespace_nowrap()
        .child({
            let shown = div().child(kit::markdown::select::label(text.to_owned()));
            #[cfg(test)]
            let shown = kit::shown_text(shown, text);
            shown
        })
        .into_any_element()
}

fn link_cell(out: &Out<'_>, width: f32, text: &str, link: &RollLink) -> AnyElement {
    let id = format!("dice-{}", link.destination());
    let keyboard = out.keyboard(&id);
    let name = format!("{} {text}", rolls::link_label(link));
    let number = kit::RollNumber::new(
        parts::child(&out.id, id),
        text.to_owned(),
        Type::Stat,
        link.clone(),
        out.text.rolls.clone(),
    )
    .in_cell(&keyboard.focus, out.ctx.as_ref())
    .w(px(width))
    .h(ABILITY_ROW);
    kit::target(keyboard.on(number, &name), name).into_any_element()
}

fn ability_row(out: &Out<'_>, entry: &Entry, ability: &str, saves: bool) -> AnyElement {
    let c = colors();
    let modifier = stat(entry, ability).map(|score| (score - 10).div_euclid(2));
    let save = stat(entry, &format!("save_{ability}"));
    let [label, score, modifier_cell] = ABILITY_CELLS;
    let name = dice_text::ability(ability).unwrap_or(ability);
    let mut row = kit::flex_row()
        .gap(XS)
        .child(cell(
            label,
            &ability[..3].to_uppercase(),
            Type::StatLabel,
            c.text,
        ))
        .child(cell(score, &value(entry, ability), Type::Stat, c.text))
        .child(match modifier {
            Some(bonus) => link_cell(
                out,
                modifier_cell,
                &crate::design::signed(bonus),
                &RollLink::d20(D20::Check, bonus, name),
            ),
            None => cell(modifier_cell, "—", Type::Stat, c.muted),
        });
    match save {
        Some(bonus) => {
            row = row.child(link_cell(
                out,
                SAVE_CELL,
                &format!("Save {}", crate::design::signed(bonus)),
                &RollLink::d20(D20::Save, bonus, name),
            ));
        }
        None if saves => row = row.child(cell(SAVE_CELL, "", Type::Stat, c.muted)),
        None => {}
    }
    row.relative()
        .children(kit::find::row_mark(
            out.find.as_ref(),
            &parts::child(&out.id, format!("ability-{ability}")),
            || {
                let bonus = modifier.map(crate::design::signed).unwrap_or_default();
                let save = save.map_or_else(String::new, |n| {
                    format!(" Save {}", crate::design::signed(n))
                });
                format!("{} {} {bonus}{save}", &ability[..3], value(entry, ability))
            },
        ))
        .into_any_element()
}

fn vitals(out: &mut Out<'_>, entry: &Entry, values: Option<&RunValues>) {
    let c = colors();
    let printed = creature::vital_rows(entry);
    let rows: Vec<(&str, String)> = if values.is_some() {
        ["ARMOR CLASS", "HIT POINTS", "INITIATIVE"]
            .into_iter()
            .map(|label| {
                (
                    label,
                    printed
                        .iter()
                        .find(|(key, _)| *key == label)
                        .map_or_else(|| "Unknown".to_owned(), |(_, text)| text.clone()),
                )
            })
            .collect()
    } else {
        printed
    };
    let mut line = kit::flex_row().flex_wrap().gap_x(L).gap_y(px(2.0));
    for (label, text) in rows {
        let run_hp = values.filter(|_| label == "HIT POINTS").map(|values| {
            crate::design::fraction(
                values
                    .current_hp
                    .map_or_else(|| "Unknown".to_owned(), |hp| hp.to_string()),
                values
                    .hp
                    .map_or_else(|| "Unknown".to_owned(), |hp| hp.to_string()),
            )
        });
        let printed = match label {
            "ARMOR CLASS" => stat(entry, "armor_class"),
            "HIT POINTS" => stat(entry, "max_hp"),
            _ => stat(entry, "initiative"),
        };
        let invalid = printed.is_none() && text != "Unknown";
        let live = values.map(|values| match label {
            "ARMOR CLASS" => values.armor_class,
            "HIT POINTS" => values.hp,
            _ => values.initiative,
        });
        let shown = live.map_or_else(
            || text.clone(),
            |n| {
                n.map_or_else(
                    || "Unknown".to_owned(),
                    |n| {
                        if label == "INITIATIVE" {
                            crate::design::signed(n)
                        } else {
                            n.to_string()
                        }
                    },
                )
            },
        );
        let shown = run_hp.unwrap_or(shown);
        let mark = out.fact_mark(|| format!("{label} {shown}"));
        let value = if invalid {
            kit::text(
                Type::Prose,
                c.result.warning,
                format!("{} {shown}", crate::gui::icons::WARN),
            )
        } else {
            kit::text(Type::Prose, c.text, shown)
        };
        let mut column = kit::v_flex()
            .pr(S)
            .child(kit::text(Type::Label, c.muted, label))
            .child(value);
        if let Some(live) = live
            && live != printed
        {
            column = column.child(kit::secondary_text(format!(
                "printed {}",
                creature::unbroken_dice(&text)
            )));
        }
        line = line.child(column.relative().children(mark));
    }
    out.push(item(line));
}

pub(super) fn stat_head(out: &mut Out<'_>, entry: &Entry, values: Option<&RunValues>) {
    if let Some(values) = values
        && out.combat.is_some()
    {
        super::combat::head(out, entry, values);
        return;
    }
    out.push(kit::gap(S));
    let words = creature::stat_identity(entry);
    let mark = out.fact_mark(|| words.clone());
    out.push(identity(words).relative().children(mark));
    out.push(heavy_rule());
    out.push(kit::gap(S));
    vitals(out, entry, values);
    out.push(kit::gap(S));
    let saves = ABILITIES
        .iter()
        .any(|ability| stat(entry, &format!("save_{ability}")).is_some());
    let any_ability = ABILITIES
        .iter()
        .any(|ability| stat(entry, ability).is_some());
    if any_ability {
        out.push(parts::rule());
        out.push(kit::gap(XS));
        let halves = ABILITIES.chunks(3).map(|half| {
            kit::v_flex().children(
                half.iter()
                    .map(|ability| ability_row(out, entry, ability, saves)),
            )
        });
        let table = kit::flex_row().flex_wrap().gap_x(XL).children(halves);
        out.push(item(table));
        out.push(kit::gap(XS));
        out.push(parts::rule());
        out.push(kit::gap(XS));
    }
    let mut details = kit::v_flex();
    for (key, label) in DETAILS {
        if let Some(text) = creature::detail(entry, key).filter(|text| !text.is_empty()) {
            let speed = values
                .and_then(|values| values.speed.as_ref())
                .filter(|_| label == "Speed");
            let (text, color) = if let Some(speed) = speed {
                (
                    splat_content_ui::roster::change_preview(&splat::content::overrides::Row {
                        label: "Speed",
                        base: text,
                        changed: speed.clone(),
                        by_hand: true,
                        in_rolls: false,
                    }),
                    colors().participant.changed,
                )
            } else {
                (text, colors().text)
            };
            let mark = out.fact_mark(|| format!("{label} {text}"));
            let row = if label == "Skills" {
                skills_detail(out, &text)
            } else {
                stat_detail(label, text, color, out.window).into_any_element()
            };
            details = details.child(div().relative().children(mark).child(row));
        }
    }
    out.push(details);
    out.push(kit::gap(XS));
    out.push(heavy_rule());
}

pub(super) fn skills_detail(out: &mut Out<'_>, text: &str) -> AnyElement {
    match out.text.skills.clone() {
        Some(markdown) => {
            let id = out.next_id("skills");
            detail_row(
                &human_label("Skills"),
                XL,
                out.entry_markdown(kit::Markdown::new(id, markdown).skills().full_width())
                    .when_some(out.jump.as_ref(), |markdown, column| {
                        markdown.jump_in(column)
                    })
                    .when_some(out.landing.as_ref(), |markdown, landing| {
                        markdown.lands(landing)
                    }),
                out.window,
            )
            .into_any_element()
        }
        None => {
            stat_detail("Skills", text.to_owned(), colors().text, out.window).into_any_element()
        }
    }
}

impl SpellLinks<'_> {
    pub(super) fn list(&mut self, out: &mut Out<'_>, spellcasting: &str, paragraph: &str) {
        let caster = crate::library::spells::caster(self.entry, spellcasting);
        let texts = splat::content::spell_list::lines(paragraph).unwrap_or_default();
        for text in texts.iter().map(String::as_str) {
            let resolved = std::sync::Arc::clone(&self.resolved);
            let fresh;
            let line = match resolved.line(text, caster, &mut self.next_list) {
                Some(line) => line,
                None => match crate::library::spells::line(
                    text,
                    caster,
                    &resolved.references,
                    self.links,
                ) {
                    Some(line) => {
                        fresh = line;
                        &fresh
                    }
                    None => continue,
                },
            };
            if out.combat.is_none() {
                out.push(parts::help(line.label.clone()));
            }
            self.draw(out, line);
            if !line.missing.is_empty() {
                out.push(parts::help(format!(
                    "Not found in this content: {}",
                    line.missing.join(", ")
                )));
            }
        }
    }

    pub(super) fn casts(&mut self, out: &mut Out<'_>, paragraph: &str) {
        let resolved = std::sync::Arc::clone(&self.resolved);
        let fresh;
        let line = match resolved.cast(paragraph, &mut self.next_cast) {
            Some(line) => line,
            None => {
                fresh = crate::library::spells::cast_line(
                    self.entry,
                    paragraph,
                    &resolved.references,
                    self.links,
                );
                fresh.as_ref()
            }
        };
        if let Some(line) = line {
            self.draw(out, line);
        }
    }

    pub(super) fn rest(&mut self, out: &mut Out<'_>, text: &str) {
        let targets = self.resolved.unlisted(text, &self.shown, self.links);
        if targets.is_empty() {
            return;
        }
        let mut line = kit::wrapping_row()
            .gap_x(S)
            .child(kit::secondary_text("Spell descriptions:"));
        for (at, target) in targets.into_iter().enumerate() {
            line = match target {
                Ok((index, name)) => line.child(out.link(format!("spell-link-{at}"), name, index)),
                Err(problem) => line.child(kit::secondary_text(problem)),
            };
        }
        out.push(item(line));
    }

    fn draw(&mut self, out: &mut Out<'_>, line: &crate::library::spells::SpellLine) {
        if out.combat.is_some() {
            super::combat::spells(out, line);
            self.shown.extend(line.tiles.iter().map(|tile| tile.open));
            return;
        }
        if line.tiles.is_empty() {
            return;
        }
        let id = out.next_id("spell-tiles");
        let mut row = kit::flex_row().flex_wrap().gap(XS);
        let mut chips = Vec::new();
        for (at, spell) in line.tiles.iter().enumerate() {
            let mut view = plain::open_tile(spell);
            let mut rolls = Vec::new();
            if let Some(ctx) = &out.ctx {
                for (place, effect, secondary) in [
                    (spell.place, spell.chip.as_ref(), false),
                    (None, spell.hit_or_miss.as_ref(), true),
                ] {
                    let Some(effect) = effect.filter(|chip| chip.can_preview()) else {
                        continue;
                    };
                    let mut roll = plain::roll_tiles(ctx, &[(place, effect.clone())])
                        .pop()
                        .unwrap();
                    if secondary {
                        roll.name = format!("{} · Hit or miss", spell.name);
                        roll.label =
                            format!("{} · {}", roll.name, rolls::tile_detail(&effect.link));
                    } else {
                        view.detail = view.facts.take().unwrap_or_default();
                        roll.name.clone_from(&spell.name);
                    }
                    roll.set_spell(spell.display.clone());
                    if secondary && let Some(fact) = effect.link.save_fact() {
                        roll.detail.push_str(&format!(" · {fact}"));
                        roll.label.push_str(&format!(" · {fact}"));
                    }
                    rolls.push(action_tile::SpellRoll {
                        view: roll,
                        link: effect.link.clone(),
                        occurrence: effect.spell_occurrence,
                        ctx,
                        source: out.text.rolls.clone(),
                    });
                    chips.push(effect.clone());
                }
            }
            view.rules = plain::Rules::Spell {
                display: spell.display.clone(),
                numbers: plain::spell_numbers(out.ctx.as_ref(), spell),
            };
            let open = out.on_open.clone();
            let link = out.entry_id(spell.open);
            let mut stops = 0;
            row = row.child(action_tile::spell_for(
                parts::child(&id, format!("spell-{at}")),
                view,
                action_tile::SpellHost::Reader(out.find.as_ref()),
                move |_, window, cx| {
                    if let (Some(open), Some(link)) = (&open, &link) {
                        open(link, window, cx);
                    }
                },
                rolls,
                |tile, name| {
                    let keys = out.keyboard(&format!("{id}-spell-{at}-{stops}"));
                    stops += 1;
                    tile.tracked(keys.focus.clone(), |element| keys.on(element, name))
                },
            ));
        }
        out.push(tiles::with_result(
            row,
            &id,
            out.ctx.as_ref(),
            &out.text.rolls,
            &chips,
        ));
        let casts: Vec<String> = out
            .ctx
            .as_ref()
            .filter(|ctx| crate::rolls::roller(ctx).is_some())
            .map(|_| {
                line.tiles
                    .iter()
                    .filter(|spell| spell.cast_on_run())
                    .map(|spell| spell.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        if let (false, Some(ctx)) = (casts.is_empty(), out.ctx.clone()) {
            let buttons: Vec<_> = casts
                .into_iter()
                .enumerate()
                .map(|(at, spell)| {
                    let ctx = ctx.clone();
                    let name = format!("Cast {spell}");
                    out.keyboard(&format!("{id}-cast-{at}"))
                        .quiet(parts::child(&id, format!("cast-{at}")), &name)
                        .density(crate::gui::theme::Density::Read)
                        .hint(format!(
                            "{spell} needs concentration: mark it on the caster"
                        ))
                        .on_click(move |_, window, _| {
                            crate::rolls::ask_cast(&ctx, &spell);
                            window.refresh();
                        })
                })
                .collect();
            out.push(item(kit::button::line(buttons)));
        }
        self.shown.extend(line.tiles.iter().map(|spell| spell.open));
    }
}
