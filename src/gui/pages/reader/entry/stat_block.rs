//! A creature's stat block: identity, vitals, the ability table with its dice cells, the detail
//! rows, then the rules prose with its actions and its spells as tiles.
use super::parts::{self, detail_row, heavy_rule, identity, item, stat_detail};
use super::{Out, combat};
use crate::design::signed;
use crate::gui::kit;
use crate::gui::kit::action_tile::{self, Press};
use crate::gui::theme::{L, S, Type, TypeExt, XL, XS, colors};
use crate::library::creature::{self, ABILITIES, ABILITY_CELLS, DETAILS, SAVE_CELL, stat, value};
use crate::library::spells::{self, Resolved, SpellLine, SpellTile};
use crate::rolls::{self, Chip, plain};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};
use splat::content::Entry;
use splat::content::dice_text::{self, D20, RollLink};
use std::sync::Arc;

const ABILITY_ROW: gpui::Pixels = px(24.0);

pub(super) type Actions = Vec<(Option<usize>, Chip)>;

pub(super) struct Prose(Vec<Step>);

enum Step {
    Tiles(Actions),
    Paragraph(SharedString),
    List { words: String, paragraph: String },
    Casts(String),
    Reuse(String),
    Rest(String),
}

impl Prose {
    pub(super) fn new(body: &str, text: &str) -> Self {
        let all = plain::actions_of(body);
        let here = plain::actions_of(text);
        let mut steps = Vec::new();
        let mut spellcasting: Option<String> = None;
        for (at, paragraph) in text.split("\n\n").map(str::trim).enumerate() {
            if paragraph.is_empty() {
                continue;
            }
            if let Some(group) = &mut spellcasting {
                if spells::aside(paragraph) {
                    continue;
                }
                if splat::content::spell_list::lines(paragraph).is_some() {
                    steps.push(Step::List {
                        words: group.split("\n\n").next().unwrap_or_default().to_owned(),
                        paragraph: paragraph.to_owned(),
                    });
                    group.push_str(&format!("\n\n{paragraph}"));
                    continue;
                }
                steps.extend(spellcasting.take().map(Step::Rest));
            }
            if let Some((_, chip)) = here.iter().find(|(place, _)| *place == at) {
                let tile = (plain::place_of(&all, chip), chip.clone());
                match steps.last_mut() {
                    Some(Step::Tiles(tiles)) => tiles.push(tile),
                    _ => steps.push(Step::Tiles(vec![tile])),
                }
                continue;
            }
            steps.push(Step::Paragraph(super::prose_text(paragraph)));
            if spells::spellcasting(paragraph) {
                spellcasting = Some(paragraph.to_owned());
            } else if spells::cast_names(paragraph).is_some() {
                steps.push(Step::Casts(paragraph.to_owned()));
            } else if let Some((_, rest)) = paragraph.split_once(" uses Spellcasting to cast ") {
                let spell = rest.split(". ").next().unwrap_or(rest);
                steps.push(Step::Reuse(spell.trim_end_matches('.').to_owned()));
            }
        }
        steps.extend(spellcasting.map(Step::Rest));
        Self(steps)
    }
}

pub(super) struct Spells {
    resolved: Arc<Resolved>,
    next_list: usize,
    next_cast: usize,
    shown: Vec<usize>,
}

impl Spells {
    pub(super) fn new(resolved: Arc<Resolved>) -> Self {
        Self {
            resolved,
            next_list: 0,
            next_cast: 0,
            shown: Vec::new(),
        }
    }

    fn draw(&mut self, out: &mut Out<'_>, line: &SpellLine) {
        if out.view.combat.is_some() {
            combat::spells(out, line);
        } else if !line.tiles.is_empty() {
            spell_tiles(out, &line.tiles);
        }
        self.shown.extend(line.tiles.iter().map(|tile| tile.open));
    }
}

pub(super) fn draw_prose(out: &mut Out<'_>, prose: &Prose, spells: &mut Spells) {
    let resolved = Arc::clone(&spells.resolved);
    let combat = out.view.combat.is_some();
    for step in &prose.0 {
        match step {
            Step::Tiles(tiles) if combat => combat::actions(out, tiles),
            Step::Tiles(tiles) => draw_tiles(out, tiles),
            Step::Paragraph(prose) => {
                if !combat || !combat::paragraph(out, prose) {
                    out.prose(prose);
                }
            }
            Step::List { words, paragraph } => {
                let Some(entry) = &out.text.entry else {
                    continue;
                };
                let caster = spells::caster(entry, words);
                for text in splat::content::spell_list::lines(paragraph).unwrap_or_default() {
                    let Some(line) = resolved.line(&text, caster, &mut spells.next_list) else {
                        out.push(parts::help(text));
                        continue;
                    };
                    if !combat {
                        out.push(parts::help(line.label.clone()));
                    }
                    spells.draw(out, line);
                    if !line.missing.is_empty() {
                        let missing = line.missing.join(", ");
                        out.push(parts::help(format!("Not found in this content: {missing}")));
                    }
                }
            }
            Step::Casts(paragraph) => {
                if let Some(Some(line)) = resolved.cast(paragraph, &mut spells.next_cast) {
                    spells.draw(out, line);
                }
            }
            Step::Reuse(printed) => {
                if combat && let Some(tile) = resolved.listed(printed) {
                    let mut tile = tile.clone();
                    tile.occurrence = None;
                    let line = SpellLine {
                        label: String::new(),
                        tiles: vec![tile],
                        missing: Vec::new(),
                    };
                    combat::spells(out, &line);
                }
            }
            Step::Rest(group) => {
                let targets = resolved.unlisted(group, &spells.shown, out.links);
                if targets.is_empty() {
                    continue;
                }
                let mut line = kit::wrapping_row()
                    .gap_x(S)
                    .child(kit::secondary_text("Spell descriptions:"));
                for (at, target) in targets.into_iter().enumerate() {
                    line = match target {
                        Ok((index, name)) => {
                            line.child(out.link(format!("spell-link-{at}"), name, index))
                        }
                        Err(problem) => line.child(kit::secondary_text(problem)),
                    };
                }
                out.push(item(line));
            }
        }
    }
}

fn draw_tiles(out: &mut Out<'_>, tiles: &Actions) {
    let id = out.next_id("tiles");
    let views = out.ctx.as_ref().map(|ctx| plain::roll_tiles(ctx, tiles));
    let mut row = kit::flex_row().flex_wrap().gap(S);
    for (at, (view, (_, chip))) in views.into_iter().flatten().zip(tiles).enumerate() {
        let keys = out.keyboard(&format!("{id}-tile-{at}"));
        let press = Press {
            link: chip.link.clone(),
            occurrence: chip.spell_occurrence,
        };
        let name = view.name.clone();
        let tile = action_tile::tile(
            parts::child(&id, format!("tile-{at}")),
            view,
            press,
            out.ctx.as_ref(),
            &out.text.rolls,
            action_tile::Layout::Row(out.view.find.as_ref()),
        );
        row = row.child(tile.tracked(keys.focus.clone(), |tile| keys.on(tile, &name)));
    }
    let chips: Vec<&Chip> = tiles.iter().map(|(_, chip)| chip).collect();
    push_with_result(out, row, &id, &chips);
}

fn push_with_result(out: &mut Out<'_>, row: gpui::Div, id: &gpui::ElementId, chips: &[&Chip]) {
    let mut block = kit::v_flex().pt(XS).pb(S).gap(XS).child(row);
    if let Some(ctx) = &out.ctx {
        let links: Vec<&RollLink> = chips.iter().map(|chip| &chip.link).collect();
        if let Some(view) = plain::armed_under(ctx, chips) {
            block = block.child(kit::roll_link::armed_line(
                &view,
                |at| parts::child(id, format!("armed-{at}")),
                |button, action| {
                    let ctx = ctx.clone();
                    button.on_click(move |_, window, _| {
                        plain::send_armed_action(&ctx, action);
                        window.refresh();
                    })
                },
            ));
        } else if out.text.rolls.sheet_id().is_none()
            && let Some(parts) = plain::preview_parts(ctx, &out.text.rolls, &links)
        {
            block = block.child(preview_line(parts));
        }
    }
    out.push(block);
}

fn preview_line(parts: Vec<plain::PreviewPart>) -> gpui::Div {
    let c = colors();
    let muted = |words| kit::text(Type::Body, c.muted, words);
    let mut line = kit::wrapping_row().gap(S).child(muted("Preview"));
    for (at, part) in parts.into_iter().enumerate() {
        if at > 0 {
            line = line.child(muted("·"));
        }
        line = match (part.name, part.hover) {
            (Some(name), Some(hover)) => {
                let words = div()
                    .id(("roll-preview-part", at))
                    .role(gpui::Role::Label)
                    .aria_label(name.clone())
                    .child(kit::text(Type::Strong, c.text, part.words));
                line.child(kit::target(
                    kit::WithTooltip::with_tooltip(words, hover),
                    name,
                ))
            }
            _ => line.child(kit::text(Type::Body, c.text, part.words)),
        };
    }
    line
}

fn spell_tiles(out: &mut Out<'_>, tiles: &[SpellTile]) {
    let id = out.next_id("spell-tiles");
    let mut row = kit::flex_row().flex_wrap().gap(XS);
    let mut chips = Vec::new();
    for (at, spell) in tiles.iter().enumerate() {
        let mut view = plain::open_tile(spell);
        let mut effects = Vec::new();
        let printed = [(&spell.chip, false), (&spell.hit_or_miss, true)];
        for (effect, second) in printed {
            let (Some(ctx), Some(effect)) = (&out.ctx, effect) else {
                continue;
            };
            if !effect.can_preview() {
                continue;
            }
            let place = spell.place.filter(|_| !second);
            let Some(mut roll) = plain::roll_tiles(ctx, &[(place, effect.clone())]).pop() else {
                continue;
            };
            if second {
                roll.name = format!("{} · Hit or miss", spell.name);
                roll.label = format!("{} · {}", roll.name, rolls::tile_detail(&effect.link));
            } else {
                view.detail = view.facts.take().unwrap_or_default();
                roll.name.clone_from(&spell.name);
            }
            roll.set_spell(spell.display.clone());
            if let Some(fact) = effect.link.save_fact().filter(|_| second) {
                roll.detail.push_str(&format!(" · {fact}"));
                roll.label.push_str(&format!(" · {fact}"));
            }
            effects.push(action_tile::SpellRoll {
                view: roll,
                link: effect.link.clone(),
                occurrence: effect.spell_occurrence,
                ctx,
                source: out.text.rolls.clone(),
            });
            chips.push(effect);
        }
        view.rules = plain::Rules::Spell {
            display: spell.display.clone(),
            numbers: plain::spell_numbers(out.ctx.as_ref(), spell),
        };
        let (open, link) = (out.view.on_open.clone(), out.entry_link(spell.open));
        let mut stops = 0;
        row = row.child(action_tile::spell_for(
            parts::child(&id, format!("spell-{at}")),
            view,
            action_tile::SpellHost::Reader(out.view.find.as_ref()),
            move |_, window, cx| {
                if let (Some(open), Some(link)) = (&open, &link) {
                    open(link, window, cx);
                }
            },
            effects,
            |tile, name| {
                let keys = out.keyboard(&format!("{id}-spell-{at}-{stops}"));
                stops += 1;
                tile.tracked(keys.focus.clone(), |tile| keys.on(tile, name))
            },
        ));
    }
    push_with_result(out, row, &id, &chips);
    if out.ctx.as_ref().and_then(rolls::roller).is_some() {
        let casts: Vec<_> = tiles.iter().filter(|spell| spell.cast_on_run()).collect();
        let casts: Vec<_> = casts
            .into_iter()
            .map(|spell| cast(out, &format!("Cast {}", spell.name), &spell.name))
            .collect();
        if !casts.is_empty() {
            out.push(item(kit::button::line(casts)));
        }
    }
}

pub(super) fn cast(out: &mut Out<'_>, label: &str, spell: &str) -> kit::Button {
    let id = out.next_id("cast");
    let (ctx, name) = (out.ctx.clone(), spell.to_owned());
    out.keyboard(&id.to_string())
        .button(
            kit::Button::quiet(id, label.to_owned()),
            &format!("Cast {spell}"),
        )
        .density(crate::gui::theme::Density::Read)
        .hint(format!("Mark concentration on {spell}"))
        .on_click(move |_, window, _| {
            if let Some(ctx) = &ctx {
                rolls::ask_cast(ctx, &name);
            }
            window.refresh();
        })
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
        .child(parts::words(text.to_owned()))
        .into_any_element()
}

fn link_cell(out: &Out<'_>, width: f32, text: &str, link: &RollLink) -> AnyElement {
    let id = format!("dice-{}", link.destination());
    let keyboard = out.keyboard(&id);
    let name = format!("{} {text}", rolls::link_label(link));
    let number = kit::RollNumber::new(
        out.child(id),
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

fn ability_row(out: &Out<'_>, entry: &Entry, ability: &str) -> AnyElement {
    let c = colors();
    let [label, score, modifier_cell] = ABILITY_CELLS;
    let name = dice_text::ability(ability).unwrap_or(ability);
    let short = ability[..3].to_uppercase();
    let printed = value(entry, ability);
    let mut words = format!("{short} {printed}");
    let mut row = kit::flex_row()
        .gap(XS)
        .child(cell(label, &short, Type::StatLabel, c.text))
        .child(cell(score, &printed, Type::Stat, c.text));
    if let Some(score) = stat(entry, ability) {
        let bonus = (score - 10).div_euclid(2);
        let link = RollLink::d20(D20::Check, bonus, name);
        words.push_str(&format!(" {}", signed(bonus)));
        row = row.child(link_cell(out, modifier_cell, &signed(bonus), &link));
    } else {
        row = row.child(cell(modifier_cell, "—", Type::Stat, c.muted));
    }
    if let Some(bonus) = stat(entry, &format!("save_{ability}")) {
        let save = format!("Save {}", signed(bonus));
        let link = RollLink::d20(D20::Save, bonus, name);
        words.push_str(&format!(" {save}"));
        row = row.child(link_cell(out, SAVE_CELL, &save, &link));
    }
    let id = out.child(format!("ability-{ability}"));
    let mark = kit::find::row_mark(out.view.find.as_ref(), &id, || words);
    row.relative().children(mark).into_any_element()
}

fn vitals(out: &mut Out<'_>, entry: &Entry) {
    let c = colors();
    let rows = creature::vital_rows(entry);
    let live = out.view.values.as_ref().map(|run| {
        let words = |n: Option<i64>| n.map_or_else(|| "Unknown".to_owned(), |n| n.to_string());
        let hp = crate::design::fraction(words(run.current_hp), words(run.hp));
        let initiative = run.initiative.map_or_else(|| words(None), signed);
        [
            ("ARMOR CLASS", words(run.armor_class), run.armor_class),
            ("HIT POINTS", hp, run.hp),
            ("INITIATIVE", initiative, run.initiative),
        ]
    });
    let shown = match live {
        Some(live) => live.map(|(label, words, n)| (label, words, Some(n))).into(),
        None => rows
            .iter()
            .map(|(l, words)| (*l, words.clone(), None))
            .collect::<Vec<_>>(),
    };
    let mut line = kit::flex_row().flex_wrap().gap_x(L).gap_y(px(2.0));
    for (label, shown, live) in shown {
        let printed = rows
            .iter()
            .find(|(key, _)| *key == label)
            .map(|(_, words)| words);
        let number = match label {
            "ARMOR CLASS" => stat(entry, "armor_class"),
            "HIT POINTS" => stat(entry, "max_hp"),
            _ => stat(entry, "initiative"),
        };
        let mark = out.fact_mark(|| format!("{label} {shown}"));
        let value = match printed.filter(|_| number.is_none()) {
            Some(_) => kit::text(
                Type::Prose,
                c.result.warning,
                format!("{} {shown}", crate::gui::icons::WARN),
            ),
            None => kit::text(Type::Prose, c.text, shown),
        };
        let note = printed.filter(|_| live.is_some_and(|live| live != number));
        let note = note.map(|words| format!("printed {}", creature::unbroken_dice(words)));
        line = line.child(
            kit::v_flex()
                .relative()
                .pr(S)
                .child(kit::text(Type::Label, c.muted, label))
                .child(value)
                .children(note.map(kit::secondary_text))
                .children(mark),
        );
    }
    out.push(item(line));
}

pub(super) fn stat_head(out: &mut Out<'_>, entry: &Entry) {
    if out.view.combat.is_some() {
        return combat::head(out, entry);
    }
    out.push(kit::gap(S));
    let words = creature::stat_identity(entry);
    let mark = out.fact_mark(|| words.clone());
    out.push(identity(words).relative().children(mark));
    out.push(heavy_rule());
    out.push(kit::gap(S));
    vitals(out, entry);
    out.push(kit::gap(S));
    if ABILITIES.iter().any(|a| stat(entry, a).is_some()) {
        let halves = ABILITIES.chunks(3).map(|half| {
            kit::v_flex().children(half.iter().map(|ability| ability_row(out, entry, ability)))
        });
        let table = kit::flex_row().flex_wrap().gap_x(XL).children(halves);
        out.push(parts::rule());
        out.push(kit::gap(XS));
        out.push(item(table));
        out.push(kit::gap(XS));
        out.push(parts::rule());
        out.push(kit::gap(XS));
    }
    let details = detail_rows(out, entry, true);
    out.push(kit::v_flex().children(details));
    out.push(kit::gap(XS));
    out.push(heavy_rule());
}

pub(super) fn detail_rows(out: &mut Out<'_>, entry: &Entry, speed: bool) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for (key, label) in DETAILS {
        let Some(mut text) = creature::detail(entry, key).filter(|text| !text.is_empty()) else {
            continue;
        };
        let mut color = colors().text;
        if label == "Speed" {
            let changed = out.view.values.as_ref().and_then(|run| run.speed.clone());
            if let Some(changed) = changed {
                color = colors().participant.changed;
                text = splat_content_ui::roster::change_preview(&splat::content::overrides::Row {
                    label,
                    base: text,
                    changed,
                    by_hand: true,
                    in_rolls: false,
                });
            } else if !speed {
                continue;
            }
        }
        let mark = out.fact_mark(|| format!("{label} {text}"));
        let row = match out.text.skills.clone().filter(|_| label == "Skills") {
            Some(words) => {
                let id = out.next_id("skills");
                let skills = out
                    .entry_markdown(kit::Markdown::new(id, words).skills().full_width())
                    .when_some(out.view.jump.as_ref(), kit::Markdown::jump_in)
                    .when_some(out.view.landing.as_ref(), kit::Markdown::lands);
                detail_row(label, XL, skills, out.window)
            }
            None => stat_detail(label, text, color, out.window),
        };
        rows.push(row.relative().children(mark).into_any_element());
    }
    rows
}
