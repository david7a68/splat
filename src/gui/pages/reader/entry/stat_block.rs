//! A creature's stat block: identity, vitals, the ability table with its dice cells, the detail
//! rows, then the rules prose with its actions, and its spells as tiles.
use super::parts::{self, detail_row, heavy_rule, identity, item, stat_detail};
use super::{Out, combat};
use crate::design::signed;
use crate::encounter_run::effect::ActionPlace;
use crate::gui::kit;
use crate::gui::kit::action_tile;
use crate::gui::theme::{Density, L, S, Type, TypeExt, XL, XS, colors};
use crate::library::creature::{self, ABILITIES, ABILITY_CELLS, DETAILS, SAVE_CELL, stat, value};
use crate::library::spells::{self, Resolved, SpellLine, SpellTile};
use crate::rolls::{self, Chip, plain};
use crate::state_context::StateContext;
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};
use pulldown_cmark::{Event, Tag};
use splat_content::content::Entry;
use splat_content::content::dice_text::{self, D20, RollLink};
use std::ops::Range;
use std::sync::Arc;

const ABILITY_ROW: gpui::Pixels = px(24.0);

/// An action and its place among the numbered ones.
type Action = (Option<usize>, Chip);

pub(super) struct Prose(Vec<Step>);

enum Step {
    /// The paragraph of the note, and the roll in it.
    Action(String, Box<Action>, Option<String>),
    Paragraph(SharedString, Option<String>),
    List {
        words: String,
        paragraph: String,
    },
    Casts(String),
    Reuse(String),
    Rest(String),
}

impl Prose {
    pub(super) fn new(
        body: &str,
        text: &str,
        places: &std::collections::HashMap<&str, ActionPlace>,
    ) -> Self {
        let all = plain::actions_of(body);
        let text = &*splat_content::content::written::shown(text);
        let here = plain::actions_of(text);
        let mut steps = Vec::new();
        let mut spellcasting: Option<String> = None;
        for (at, (.., paragraph)) in dice_text::paragraphs(text).enumerate() {
            if paragraph.is_empty() {
                continue;
            }
            if let Some(group) = &mut spellcasting {
                if splat_content::content::spell_list::lines(paragraph).is_some() {
                    steps.push(Step::List {
                        words: group.split("\n\n").next().unwrap_or_default().to_owned(),
                        paragraph: paragraph.to_owned(),
                    });
                    group.push_str(&format!("\n\n{paragraph}"));
                    continue;
                }
                steps.extend(spellcasting.take().map(Step::Rest));
            }
            let counter = if paragraph
                .replace('*', "")
                .starts_with("Legendary Action Uses:")
            {
                Some("legendary".to_owned())
            } else {
                places.get(paragraph).map(|place| place.source())
            };
            if let Some((_, chip)) = here.iter().find(|(place, _)| *place == at) {
                let place = plain::place_of(&all, chip);
                let mut chip = chip.clone();
                chip.occurrence = place.and_then(|index| all[index].1.occurrence);
                let counter = match chip.occurrence {
                    Some(rolls::Occurrence::Action(place)) => Some(place.source()),
                    _ => counter,
                };
                let action = (place, chip);
                steps.push(Step::Action(
                    paragraph.to_owned(),
                    Box::new(action),
                    counter,
                ));
                continue;
            }
            steps.push(Step::Paragraph(super::prose_text(paragraph), counter));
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
        if matches!(step, Step::Action(..) | Step::Paragraph(..)) {
            out.break_here(false);
        }
        match step {
            Step::Action(paragraph, step, counter) => {
                action(out, paragraph, step, counter.as_deref())
            }
            Step::Paragraph(prose, counter) => {
                if let Some(control) = counter
                    .as_deref()
                    .and_then(|source| combat::counter(out, source))
                {
                    out.push(control);
                }
                if !combat || !combat::paragraph(out, prose) {
                    out.prose(prose);
                }
            }
            Step::List { words, paragraph } => {
                let Some(entry) = &out.text.entry else {
                    continue;
                };
                let caster = spells::caster(entry, words);
                for text in splat_content::content::spell_list::lines(paragraph).unwrap_or_default()
                {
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

/// One action as the book prints it: its name and when it is ready, then its whole rule. Every
/// reader draws it here, also the one in a fight.
fn action(out: &mut Out<'_>, paragraph: &str, action: &Action, counter: Option<&str>) {
    let Some(ctx) = out.ctx.clone() else { return };
    let Some(view) = plain::roll_tiles(&ctx, std::slice::from_ref(action)).pop() else {
        return;
    };
    let c = colors();
    let (chip, name) = (&action.1, view.name);
    let (number, source) = plain::numbered(paragraph);
    let fight = out.view.combat.is_some();
    let title = title_of(chip);
    let ready = title.strip_prefix(&*name).unwrap_or_default().trim();
    let ready = ready.trim_matches(['(', ')']).to_owned();
    let id = out.next_id("action");
    let row = kit::h_flex()
        .id(id.clone())
        .flex_grow(1.)
        .min_h(Density::Read.control())
        // The ground and its bar have room before the icon, which stays at the text edge.
        .ml(-XS)
        .pl(XS)
        .flex_wrap()
        .gap_x(S)
        .child(kit::icon(view.icon, Type::Body, c.muted))
        .child(kit::text::one_line(
            Type::Strong,
            c.text,
            format!("{number}{name}"),
        ))
        .children((!ready.is_empty()).then(|| kit::secondary_text(ready)))
        .children(view.keys.map(kit::secondary_text));
    let row = if rolls::roller(&ctx).is_some() || chip.can_preview() {
        let (source, link) = (&out.text.rolls, chip.link.clone());
        let ask = rolls::Ask::action(Some(&ctx), source, link, chip.occurrence);
        let row = row
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .when(view.armed, kit::selected_look);
        let row = kit::tooltip::above(row, view.tip.join("\n"));
        let row = kit::roll_link::bind(row, id.clone(), ask, None, rolls::inspired(&ctx));
        let row = out.keyboard(&id.to_string()).on(row, &name);
        kit::named_target(row, gpui::Role::Button, name.clone())
    } else {
        kit::target(row, name.clone())
    };
    let armed = (!fight).then(|| armed(out, &id, &[chip])).flatten();
    // On the line of the name, so that it stands with no other action.
    let counter = counter.and_then(|source| combat::counter(out, source));
    let line = kit::h_flex().w_full().flex_wrap().gap_x(S);
    out.push(line.child(row).children(counter).children(armed));
    let text = out
        .actions
        .borrow_mut()
        .entry(source.to_owned())
        .or_insert_with(|| action_text(&ctx, source, chip, &name))
        .clone();
    let id = out.next_id("prose");
    let prose = kit::Markdown::new(id, text).roll_occurrence(chip.occurrence);
    let prose = out.document_of(prose);
    out.items.push(prose);
}

fn title_of(chip: &Chip) -> &str {
    crate::design::reader::run_in_title(&chip.text).unwrap_or_default()
}

/// The words of the note after the title, with each printed number as a roll of its own. In a
/// fight, a save after a hit also asks for its target.
pub fn action_text(ctx: &StateContext, source: &str, chip: &Chip, name: &str) -> SharedString {
    let Some(plain::Reading {
        plain,
        places,
        title,
        rolls: read,
    }) = plain::Reading::of(source)
    else {
        return source.to_owned().into();
    };
    let title = places.get(title).map_or(source.len(), |dot| dot + 1);
    let rest = source[title..].trim_start_matches(plain::STYLE);
    let start = source.len() - rest.trim_start().len();
    let (mut styles, mut closed) = (Vec::new(), Vec::new());
    for (event, range) in splat_content::content::note_events(source) {
        match event {
            Event::Start(Tag::Strong) => styles.push((range, 2)),
            Event::Start(Tag::Emphasis) => styles.push((range, 1)),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) | Event::Code(_) => {
                closed.push(range);
            }
            _ => {}
        }
    }
    let spans = read.into_iter().map(|span| {
        let range = places[span.range.start]..places[span.range.end - 1] + 1;
        (span, range)
    });
    let held = |at: usize| closed.iter().any(|closed| closed.contains(&at));
    let spans = spans.filter(|(_, range)| range.start >= start && !held(range.start));
    let spans: Vec<_> = spans.collect();
    let is_save = |link: &RollLink| matches!(link, RollLink::SaveDc { .. });
    // A roll is one link in one style: a style that has an end in it does not draw.
    let (styles, cut): (Vec<_>, Vec<_>) = styles.into_iter().partition(|(style, mark)| {
        let words = style.start + mark..style.end - mark;
        let rolls = spans.iter().filter(|(span, _)| !is_save(&span.link));
        let mut met = rolls.filter(|(_, roll)| roll.start < words.end && words.start < roll.end);
        met.all(|(_, roll)| words.start <= roll.start && roll.end <= words.end)
    });
    let cut = cut.into_iter();
    let cut = cut
        .flat_map(|(style, mark)| [style.start..style.start + mark, style.end - mark..style.end]);
    let cut: Vec<_> = cut.collect();
    let write = |range: Range<usize>, prose: &mut String| {
        let letters = source[range.clone()].char_indices();
        let kept =
            letters.filter(|(at, _)| !cut.iter().any(|cut| cut.contains(&(range.start + at))));
        prose.extend(kept.map(|(_, letter)| letter));
    };
    // A style that starts in the title and goes on after it.
    let goes_on = styles
        .iter()
        .filter(|(style, _)| style.start < title && style.end > start);
    let mut prose: String = goes_on.map(|(_, mark)| &"**"[..*mark]).collect();
    let mut end = start;
    for (span, range) in spans {
        // `Attack Roll: +17 to hit` names one number in two ways.
        if range.start < end {
            continue;
        }
        write(end..range.start, &mut prose);
        end = range.end;
        if is_save(&span.link) {
            write(range, &mut prose);
            if span.link != chip.link && rolls::roller(ctx).is_some() {
                let choose = span.link.markdown("Choose a target");
                prose.push_str(&format!(" ({choose})"));
            }
            continue;
        }
        let shown = &plain[span.range.clone()];
        let (link, words) = match plain::adjusted(ctx, &span.link) {
            RollLink::D20 { bonus, .. } => (RollLink::d20(D20::Attack, bonus, name), signed(bonus)),
            RollLink::Damage { parts, .. } => {
                let part = &parts[span.part];
                let printed = matches!(&span.link, RollLink::Damage { parts, .. }
                    if parts[span.part] == *part);
                let words = if printed {
                    shown.to_owned()
                } else {
                    part.dice.replace('−', "-")
                };
                (RollLink::damage(name, part), words)
            }
            _ => (span.link, shown.to_owned()),
        };
        prose.push_str(&link.markdown(&words.replace(' ', "\u{a0}")));
    }
    write(end..source.len(), &mut prose);
    prose.into()
}

/// What an armed action waits for.
fn armed(out: &Out<'_>, id: &gpui::ElementId, chips: &[&Chip]) -> Option<gpui::Div> {
    let ctx = out.ctx.as_ref()?;
    let view = plain::armed_under(ctx, chips)?;
    let hint = kit::roll_link::armed_hint(&view);
    let actions = kit::roll_link::armed_actions(
        &view,
        |words| parts::child(id, format!("armed-{words}")),
        |button, action| {
            let ctx = ctx.clone();
            button.on_click(move |_, window, _| {
                plain::send_armed_action(&ctx, action);
                window.refresh();
            })
        },
    );
    Some(kit::v_flex().gap(XS).child(hint).child(actions))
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
            effects.push(action_tile::Roll {
                view: roll,
                link: effect.link.clone(),
                occurrence: effect.occurrence,
                ctx: Some(ctx),
                source: &out.text.rolls,
            });
            chips.push(effect);
        }
        view.rules = plain::Rules::Spell {
            display: spell.display.clone(),
            numbers: plain::spell_numbers(out.ctx.as_ref(), spell),
        };
        let open = out.opener(spell.open);
        let mut stops = 0;
        row = row.child(action_tile::spell(
            parts::child(&id, format!("spell-{at}")),
            view,
            action_tile::SpellHost::Reader,
            move |_, window, cx| open(window, cx),
            effects,
            |tile, name| {
                let keys = out.keyboard(&format!("{id}-spell-{at}-{stops}"));
                stops += 1;
                tile.tracked(keys.focus.clone(), |tile| keys.on(tile, name))
            },
        ));
    }
    let armed = armed(out, &id, &chips);
    out.push(
        kit::v_flex()
            .pt(XS)
            .pb(S)
            .gap(XS)
            .child(row)
            .children(armed),
    );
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
    let name = rolls::number_name(link, text);
    let number = kit::RollNumber::new(
        out.child(id),
        text.to_owned(),
        Type::Stat,
        link.clone(),
        out.text.rolls.clone(),
    )
    .in_column()
    .tracked(&keyboard.focus, keyboard.ring, out.ctx.as_ref())
    .justify_end()
    .w(px(width))
    .h(ABILITY_ROW);
    keyboard.on(number, &name).into_any_element()
}

fn ability_head(saves: bool) -> gpui::Div {
    let [label, score, modifier] = ABILITY_CELLS;
    let head = |words, width| {
        let words = kit::text(Type::Label, colors().muted, words).whitespace_nowrap();
        kit::flex_row().w(px(width)).justify_end().child(words)
    };
    kit::flex_row()
        .gap(XS)
        .child(head("MOD", label + score + modifier + f32::from(XS) * 2.))
        .children(saves.then(|| head("SAVE", SAVE_CELL)))
}

fn ability_row(out: &Out<'_>, entry: &Entry, ability: &str) -> AnyElement {
    let c = colors();
    let [label, score, modifier_cell] = ABILITY_CELLS;
    let name = dice_text::ability(ability).unwrap_or(ability);
    let short = ability[..3].to_uppercase();
    let printed = value(entry, ability);
    let mut row = kit::flex_row()
        .gap(XS)
        .child(cell(label, &short, Type::StatLabel, c.text))
        .child(cell(score, &printed, Type::Stat, c.text));
    if let Some(score) = stat(entry, ability) {
        let bonus = (score - 10).div_euclid(2);
        let link = RollLink::d20(D20::Check, bonus, name);
        row = row.child(link_cell(out, modifier_cell, &signed(bonus), &link));
    } else {
        row = row.child(cell(modifier_cell, "—", Type::Stat, c.muted));
    }
    if let Some(bonus) = stat(entry, &format!("save_{ability}")) {
        let link = RollLink::d20(D20::Save, bonus, name);
        row = row.child(link_cell(out, SAVE_CELL, &signed(bonus), &link));
    }
    kit::find::line(row)
}

/// The roll that a vital number prints: the initiative, or the dice of the hit points.
fn roll_of(label: &str, entry: &Entry, shown: &str) -> Option<RollLink> {
    match label {
        "INITIATIVE" => {
            let bonus = stat(entry, "initiative")?;
            Some(RollLink::d20(D20::Check, bonus, "Initiative"))
        }
        "HIT POINTS" => {
            let mut dice = dice_text::loose(shown, "Hit Points").into_iter();
            dice.next().map(|(_, link)| link)
        }
        _ => None,
    }
}

fn vital_roll(out: &Out<'_>, shown: &str, link: RollLink) -> gpui::Div {
    let id = format!("vital-{}", rolls::link_label(&link));
    let keyboard = out.keyboard(&id);
    let name = rolls::number_name(&link, shown);
    let (id, words, source) = (out.child(id), shown.to_owned(), out.text.rolls.clone());
    let number = kit::RollNumber::new(id, words, Type::Prose, link, source);
    let number = number.tracked(&keyboard.focus, keyboard.ring, out.ctx.as_ref());
    kit::h_flex().child(keyboard.on(number, &name))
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
        None => {
            let empty: Vec<_> = creature::empty_vitals(entry).collect();
            let row = |label| {
                let row = rows.iter().find(|(key, _)| *key == label);
                let words = row.map(|(_, words)| words.clone());
                let words = words.or_else(|| empty.contains(&label).then(|| "—".to_owned()))?;
                Some((label, words, None))
            };
            let labels = ["ARMOR CLASS", "HIT POINTS", "INITIATIVE"];
            labels.into_iter().filter_map(row).collect::<Vec<_>>()
        }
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
        let value = match printed.filter(|_| number.is_none()) {
            Some(_) => kit::text(
                Type::Prose,
                c.result.warning,
                format!("{} {shown}", crate::gui::icons::WARN),
            ),
            None => match roll_of(label, entry, &shown).filter(|_| live.is_none()) {
                Some(link) => vital_roll(out, &shown, link),
                None if live.is_none() && printed.is_none() => {
                    kit::text(Type::Prose, c.muted, shown)
                }
                None => kit::text(Type::Prose, c.text, shown),
            },
        };
        let note = printed.filter(|_| live.is_some_and(|live| live != number));
        let note = note.map(|words| format!("printed {}", creature::unbroken_dice(words)));
        let fact = kit::v_flex()
            .pr(S)
            .child(kit::text(Type::Label, c.muted, label))
            .child(value)
            .children(note.map(kit::secondary_text));
        line = line.child(kit::find::line(fact));
    }
    out.push(item(line));
}

pub(super) fn abilities(out: &Out<'_>, entry: &Entry) -> Option<AnyElement> {
    ABILITIES.iter().find(|a| stat(entry, a).is_some())?;
    let halves = ABILITIES.chunks(3).map(|half| {
        let saves = |ability: &&str| stat(entry, &format!("save_{ability}")).is_some();
        kit::v_flex()
            .child(ability_head(half.iter().any(saves)))
            .children(half.iter().map(|ability| ability_row(out, entry, ability)))
    });
    let table = kit::flex_row().flex_wrap().gap_x(XL).children(halves);
    Some(out.measured(item(table)))
}

pub(super) fn stat_head(out: &mut Out<'_>, entry: &Entry) {
    if out.view.combat.is_some() {
        return combat::head(out, entry);
    }
    out.push(kit::gap(S));
    if let Some(member) = out.view.member.take() {
        out.push(member.numbers);
    } else {
        out.push(identity(creature::stat_identity(entry)));
        out.push(heavy_rule());
        out.push(kit::gap(S));
        vitals(out, entry);
    }
    out.push(kit::gap(S));
    if let Some(table) = abilities(out, entry) {
        out.push(parts::rule());
        out.push(kit::gap(XS));
        out.items.push(table);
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
                text = splat_content_ui::roster::change_preview(
                    &splat_content::content::overrides::Row {
                        label,
                        base: text,
                        changed,
                        by_hand: true,
                        in_rolls: false,
                    },
                );
            } else if !speed {
                continue;
            }
        }
        let row = match out.text.skills.clone().filter(|_| label == "Skills") {
            Some(words) => {
                let id = out.next_id("skills");
                let skills = out
                    .entry_markdown(kit::Markdown::new(id, words).skills().full_width())
                    .when_some(out.view.landing.as_ref(), kit::Markdown::lands);
                detail_row(label, skills, out.window)
            }
            None => stat_detail(label, text, color, out.window),
        };
        rows.push(row);
    }
    rows
}
