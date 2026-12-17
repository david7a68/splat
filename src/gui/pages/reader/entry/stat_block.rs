//! A creature's stat block: identity, vitals, the ability table with
//! its dice cells, the detail rows, then the rules prose with its actions as tiles and its
//! Spellcasting lists as spell tiles.
use super::parts::{self, detail_row, heavy_rule, identity, item, stat_detail};
use super::tiles;
use super::{Out, SpellLinks};
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::kit::action_tile::Press;
use crate::gui::theme::{HAIRLINE_WIDTH, L, RADIUS_CONTROL, S, Type, TypeExt, XL, XS, colors};
use crate::library::creature::{self, ABILITIES, ABILITY_CELLS, DETAILS, SAVE_CELL, stat, value};
use crate::library::presentation::ReadingSection;
use crate::library::view::RunValues;
use crate::rolls::{self, plain};
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, div, prelude::*, px,
};
use kit::WithTooltip;
use splat::content::Entry;
use splat::content::dice_text::{self, D20, RollLink};

/// The ability table's row height: a pointer target, as its numbers roll.
const ABILITY_ROW: Pixels = px(24.0);

/// A styled stat block's sections, worked out once (`text::EntryText`): each one's heading (none
/// for its intro and its source text) and its rules prose.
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

/// The rules prose that follows a styled creature's stats.
pub(super) fn show(
    out: &mut Out<'_>,
    sections: &[(Option<gpui::SharedString>, Prose)],
    values: Option<&RunValues>,
    spells: &mut SpellLinks<'_>,
) {
    // A styled stat block's first heading is Markdown's after this gap.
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

/// Rules text, read once: its paragraphs and its action tiles, in the order they are drawn.
/// `text` is one part of the entry's `body`. A tile's number is its action's place in the whole
/// body's list, which is the list Ctrl+number arms from.
pub(super) struct Prose {
    steps: Vec<Step>,
}

/// One step of drawing rules text.
enum Step {
    /// Action tiles, one row.
    Tiles(Vec<(Option<usize>, crate::rolls::Chip)>),
    /// A paragraph as prose (`Out::prose`); its lines one by one when one is a Speed line, so a
    /// run's own speed can stand in its place.
    Paragraph {
        prose: gpui::SharedString,
        speed: Option<Vec<SpeedLine>>,
    },
    /// A list of spells after its Spellcasting paragraph's `words` (`SpellLinks::list`).
    List { words: String, paragraph: String },
    /// A paragraph that casts spells by name (`SpellLinks::casts`).
    Casts(String),
    /// An action referring back to a printed Spellcasting option.
    Reuse(String),
    /// The end of a Spellcasting paragraph and its lists (`SpellLinks::rest`).
    Rest(String),
}

/// One line of a paragraph that has a Speed line.
enum SpeedLine {
    /// The printed speed, after `Speed `.
    Printed(String),
    Prose(gpui::SharedString),
}

impl Prose {
    /// The rules text `text` of an entry whose whole rules are `body`. With no `spells`, a list
    /// of spells is prose.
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
            // A Spellcasting paragraph's lists follow it, each spell a link.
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
            // A paragraph with an attack, a save or damage is an action tile; its text is in
            // hover.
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

/// Draw rules text read by [`Prose::new`]: with `spells` exactly when it was read with them.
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
                    // This is a reference, not another allotment.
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

/// One row of action tiles, each a roll the run can arm.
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
                Press::Roll {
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

/// A Speed row whose run value differs from the printed one, in the changed colour.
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

/// One cell of the ability table: numbers stand on their right edge, so a column reads down.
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

/// A right-aligned number in the ability table that rolls.
fn link_cell(out: &Out<'_>, width: f32, text: &str, link: &RollLink) -> AnyElement {
    let c = colors();
    let ctx = out.ctx.clone();
    let entry = out.text.rolls.clone();
    let pressed = link.clone();
    let keyboard = out.keyboard(&format!("dice-{}", link.destination()));
    let control = keyboard.focus.clone();
    let id = parts::child(&out.id, format!("dice-{}", link.destination()));
    let element = div()
        .id(id)
        .w(px(width))
        .h(ABILITY_ROW)
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .rounded(RADIUS_CONTROL)
        .cursor_pointer()
        // Tab reaches it (its own focus handle and ring, `Out::keyboard`); Enter or Space
        // rolls it.
        .ty(Type::Stat)
        .text_color(c.accent)
        .hover(move |s| s.text_color(c.focus))
        .whitespace_nowrap()
        .role(gpui::Role::Button)
        .aria_label(crate::rolls::hint(link))
        .child(
            div()
                .border_b(HAIRLINE_WIDTH)
                .border_color(c.accent.opacity(0.6))
                .child({
                    let shown = div().child(kit::markdown::select::label(text.to_owned()));
                    #[cfg(test)]
                    let shown = kit::shown_text(shown, text);
                    shown
                }),
        )
        .relative()
        .children(kit::roll_link::result(ctx.as_ref(), &control))
        .with_tooltip(crate::rolls::hint(link))
        .on_click(move |_, window, _| {
            if let Some(ctx) = &ctx {
                // Named at the press: the reader drawn last is not the one pressed.
                let keys = window.modifiers();
                kit::roll_link::pressed(ctx, &control);
                crate::rolls::ask_pressed(
                    ctx,
                    &entry,
                    &pressed,
                    keys.shift,
                    keys.control || keys.platform,
                );
                window.refresh();
            }
        });
    let name = format!("{} {text}", dice_name(link));
    let element = keyboard.on(element, &name);
    kit::target(element, name).into_any_element()
}

/// The name of a dice cell for tests and the harness (`Strength +6`).
fn dice_name(link: &RollLink) -> String {
    crate::rolls::link_label(link).to_owned()
}

/// One ability row: label, score, the modifier that rolls a check, and the save.
fn ability_row(out: &Out<'_>, entry: &Entry, ability: &str, saves: bool) -> AnyElement {
    let c = colors();
    let modifier = stat(entry, ability).map(|score| (score - 10).div_euclid(2));
    // An absent override does not establish proficiency or a save total.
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

/// Armor class, hit points and initiative under capital labels, side by side.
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

/// Identity, vitals, abilities and details: what the entry has, and no empty cells.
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
    // The rulebook's table: physical abilities beside mental ones, with a clear gutter between
    // them. A creature with no saving throw has no Save column. A column too narrow for both
    // halves puts the mental half under the physical one.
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

/// The Skills row, each bonus a dice link whose target covers its skill's name.
pub(super) fn skills_detail(out: &mut Out<'_>, text: &str) -> AnyElement {
    // Made once with the entry's words (`text::EntryText::skills`).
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
    /// A list of spells (`At Will: Druidcraft, Light`) after its Spellcasting paragraph: its
    /// label, its tiles, and the spells not found.
    pub(super) fn list(&mut self, out: &mut Out<'_>, spellcasting: &str, paragraph: &str) {
        let caster = crate::library::spells::caster(self.entry, spellcasting);
        let texts = splat::content::spell_list::lines(paragraph).unwrap_or_default();
        for text in texts.iter().map(String::as_str) {
            // Resolved with the entry, unless the reader's words differ from its body's.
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

    /// After a paragraph that casts spells by name: their tiles.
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

    /// After a Spellcasting paragraph and its lists: the spells they name or the entry gives
    /// that no list showed, as links.
    pub(super) fn rest(&mut self, out: &mut Out<'_>, text: &str) {
        let targets = self.resolved.unlisted(text, &self.shown, self.links);
        if targets.is_empty() {
            return;
        }
        let mut line = kit::wrapping_row()
            .gap_x(S)
            .child(kit::secondary_text("Spell descriptions:"));
        for (at, target) in targets.into_iter().enumerate() {
            if let Some((index, name)) = target {
                // The entry's own link: on Tab it comes into the reader's view.
                line = line.child(out.link(format!("spell-link-{at}"), name, index));
            } else {
                line = line.child(
                    div()
                        .id(parts::child(&out.id, format!("spell-gone-{at}")))
                        .child(kit::secondary_text("Spell unavailable"))
                        .with_tooltip(
                            "This spell cannot be found, or two files claim to be the same entry in this package.",
                        ),
                );
            }
        }
        out.push(item(line));
    }

    /// A line's spells as a row of tiles: each that rolls, and each that opens its spell.
    fn draw(&mut self, out: &mut Out<'_>, line: &crate::library::spells::SpellLine) {
        if out.combat.is_some() {
            super::combat::spells(out, line);
            self.shown.extend(line.tiles.iter().map(|tile| tile.open));
            return;
        }
        let mut tiles = Vec::new();
        let mut chips = Vec::new();
        let mut read = kit::wrapping_row().gap_x(S);
        let mut any = false;
        let id = out.next_id("spell-tiles");
        for (at, spell) in line.tiles.iter().enumerate() {
            let link = out.entry_id(spell.open);
            // Only combat can ask a target to save. A save with no damage
            // has nothing to preview in a reference reader.
            if let (Some(chip), Some(ctx)) = (&spell.chip, &out.ctx)
                && chip.can_preview()
            {
                let effects = std::iter::once((spell.place, chip)).chain(
                    spell
                        .hit_or_miss
                        .iter()
                        .filter(|save| save.can_preview())
                        .map(|save| (None, save)),
                );
                for (i, (place, effect)) in effects.enumerate() {
                    let mut view = plain::roll_tiles(ctx, &[(place, effect.clone())])
                        .pop()
                        .unwrap();
                    if i == 0 {
                        view.rules = plain::Rules::Spell {
                            display: spell.display.clone(),
                            numbers: plain::spell_numbers(Some(ctx), spell),
                        };
                    } else {
                        view.name = format!("{} · Hit or miss", spell.name);
                        view.label =
                            format!("{} · {}", view.name, rolls::tile_detail(&effect.link));
                        view.set_spell(spell.display.clone());
                    }
                    tiles.push((
                        view,
                        Press::Roll {
                            link: effect.link.clone(),
                            occurrence: effect.spell_occurrence,
                        },
                    ));
                    chips.push(effect.clone());
                }
                if link.is_some() {
                    any = true;
                    read = read.child(out.link(
                        format!("{id}-read-{at}"),
                        format!("Read {}", spell.name),
                        spell.open,
                    ));
                }
            } else {
                let open = out.on_open.clone();
                tiles.push((
                    plain::open_tile(spell),
                    Press::Open(std::rc::Rc::new(move |_, window, cx| {
                        if let (Some(open), Some(link)) = (&open, &link) {
                            open(link, window, cx);
                        }
                    })),
                ));
            }
        }
        let keys = (0..tiles.len())
            .map(|at| out.keyboard(&format!("{id}-tile-{at}")))
            .collect();
        let row = tiles::tile_row(
            &id,
            out.ctx.as_ref(),
            &out.text.rolls,
            (tiles, keys),
            &chips,
        );
        out.push(row);
        if any {
            out.push(item(read));
        }
        // On the run, a concentration spell with no roll has Cast: its caster concentrates on
        // it (`Run::concentrate_on`, as a tile that rolls does when it arms).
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
                    // Tab reaches it with the ring, and scrolls it into view (`Out::keyboard`).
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
