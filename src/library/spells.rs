//! A stat block's spells as tiles
#![warn(deprecated)]
use super::{reader, view::Links};
use crate::rolls::{Chip, SpellOccurrence};
use splat::content::{
    Entry, Reference,
    spell::Spell,
    spell_rolls::{Caster, spell_rolls},
};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct SpellTile {
    pub name: String,
    pub open: usize,
    pub facts: String,
    pub text: String,
    pub chip: Option<Chip>,
    pub hit_or_miss: Option<Chip>,
    pub place: Option<usize>,
    pub concentration: bool,
    item: usize,
    pub occurrence: Option<SpellOccurrence>,
    pub printed: String,
    pub cast_level: Option<u32>,
    pub base_level: Option<u32>,
    pub display: Arc<reader::SpellDisplay>,
    pub extra_dice: Vec<(String, splat::content::dice_text::RollLink)>,
}

impl SpellTile {
    pub fn cast_on_run(&self) -> bool {
        self.chip.is_none() && self.concentration
    }
}

pub struct SpellLine {
    pub label: String,
    pub tiles: Vec<SpellTile>,
    pub missing: Vec<String>,
}

pub use splat::content::spell_list::list_line;
use splat::content::spell_list::{self, Item, list_items};
#[cfg(test)]
use splat::content::spell_list::{item_name, plain_label};

pub fn caster(entry: &Entry, spellcasting: &str) -> Caster {
    let data = super::creature::feature(entry, "spellcasting")
        .and_then(|feature| feature["save_dc"].as_i64());
    let dc = data.or(dc_in(spellcasting));
    let attack = Caster::attack_in(spellcasting).or(dc.map(|dc| dc - 8));
    numbers(entry, dc, attack)
}

fn numbers(entry: &Entry, dc: Option<i64>, attack: Option<i64>) -> Caster {
    let proficiency = entry.shown_body().split_once("PB +").and_then(|(_, rest)| {
        rest.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse::<i64>()
            .ok()
    });
    Caster {
        dc,
        attack,
        modifier: attack.zip(proficiency).map(|(attack, pb)| attack - pb),
    }
}

fn dc_in(words: &str) -> Option<i64> {
    let (_, rest) = words.split_once("spell save DC ")?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

pub fn spellcasting(paragraph: &str) -> bool {
    let named = crate::design::reader::run_in_title(paragraph).is_some_and(|title| {
        title
            .split(" (")
            .next()
            .is_some_and(|name| name == "Spellcasting" || name.ends_with(" Spellcasting"))
    });
    named && (paragraph.contains("following spell") || paragraph.trim_end().ends_with(':'))
}

fn facts(
    display: &mut reader::SpellDisplay,
    concentration: bool,
    cast: Option<u32>,
    chip: Option<&Chip>,
    text: &str,
) -> String {
    let mut facts = Vec::new();
    match cast {
        Some(0) => facts.push("Cantrip".to_owned()),
        Some(level) => facts.push(format!("Level {level}")),
        None => {}
    }
    let fact = |name: &str| {
        let mut known = display.facts.iter();
        known
            .find(|(label, _)| label == name)
            .map(|(_, value)| value.clone())
    };
    // The trigger of a reaction is a sentence. It is in the card and in the entry.
    let time = fact("Casting time");
    facts.extend(time.map(|time| time.split(", ").next().unwrap_or_default().to_owned()));
    let range = fact("Range");
    let has_area = range.as_deref().is_some_and(|range| range.contains('('));
    facts.extend(range);
    if chip.is_some()
        && !has_area
        && let Some(area) = crate::rolls::area(&text.to_lowercase())
    {
        display.facts.push(("Area".into(), area.clone()));
        facts.push(area);
    }
    if concentration {
        facts.push("Concentration".to_owned());
    }
    if let Some(fact) = chip.and_then(|chip| chip.link.save_fact()) {
        display.facts.push(("Save".into(), fact.into()));
        facts.push(fact.to_owned());
    }
    facts.join(" · ")
}

fn tile(
    listed: &Item<'_>,
    open: usize,
    spell: Spell<'_>,
    builtin: bool,
    caster: Caster,
    item: usize,
) -> SpellTile {
    let name = listed.name;
    let text = splat::content::uses::without_comments(spell.description);
    let level = spell.level();
    let cast = listed.level.or(level);
    let mut rolls = level
        .zip(cast)
        .into_iter()
        .flat_map(|(level, cast)| spell_rolls(name, &text, level, cast, &caster));
    let chip = rolls.next().and_then(|link| Chip::new(link, text.clone()));
    let hit_or_miss = rolls.next().and_then(|link| Chip::new(link, text.clone()));
    let mut display = reader::SpellDisplay::new(&spell, builtin);
    let mut concentration = spell.concentration();
    if let Some(note) = listed.note {
        let lower = note.to_ascii_lowercase();
        concentration &= !lower.contains("no concentration");
        if listed
            .level
            .is_none_or(|level| lower != format!("level {level} version"))
        {
            display.facts.push(("This cast".into(), note.into()));
        }
    }
    let facts = facts(&mut display, concentration, cast, chip.as_ref(), &text);
    let for_cast = |chip| Chip {
        facts: Some(facts.clone()),
        concentration,
        ..chip
    };
    let chip = chip.map(for_cast);
    let hit_or_miss = hit_or_miss.map(for_cast);
    if let Some(fact) = hit_or_miss.as_ref().and_then(|save| save.link.save_fact()) {
        display.facts.push(("Hit or miss".into(), fact.into()));
    }
    if let Some(level) = cast.filter(|_| cast != level)
        && let Some((_, value)) = display.facts.iter_mut().find(|(key, _)| key == "Level")
    {
        display.printed_level = spell.level();
        *value = level.to_string();
    }
    let mut extra_dice = Vec::new();
    if level == cast && level.is_some_and(|n| n > 0) {
        use splat::content::dice_text::{self, RollLink};
        for span in dice_text::find(splat::content::spell::Scaling::of(&text).base, name) {
            if let RollLink::Dice { dice, .. } = &span.link {
                extra_dice.push((dice.clone(), span.link));
            }
        }
    }
    SpellTile {
        name: name.to_owned(),
        open,
        facts,
        text,
        chip,
        hit_or_miss,
        place: None,
        concentration,
        item,
        occurrence: None,
        printed: listed.printed.to_owned(),
        cast_level: cast,
        base_level: level,
        display: Arc::new(display),
        extra_dice,
    }
}

fn spell_name(name: &str) -> String {
    name.replace('’', "'").to_ascii_lowercase()
}

fn item_tile<'a>(
    position: usize,
    item: &Item<'_>,
    caster: Caster,
    mut references: impl Iterator<Item = &'a (usize, String)>,
    links: &dyn Links,
) -> Result<SpellTile, String> {
    let name = item.name;
    let straight = name.replace('’', "'");
    let curly = name.replace('\'', "’");
    let named = |name: &str| {
        [name, &straight, &curly]
            .into_iter()
            .find_map(|name| links.spell_named(name))
    };
    let key = spell_name(name);
    let found = references
        .find(|(_, spell)| spell_name(spell) == key)
        .cloned()
        .or_else(|| named(name))
        .or_else(|| {
            let (_, rest) = straight.split_once("'s ")?;
            named(rest)
        });
    let Some((open, spell)) = found.and_then(|(open, _)| Some((open, links.entry(open)?.spell()?)))
    else {
        return Err(name.to_owned());
    };
    Ok(tile(
        item,
        open,
        spell,
        links.is_builtin(open),
        caster,
        position,
    ))
}

pub type SpellReference = Result<(usize, String), String>;

pub fn references(entry: &Entry, links: &dyn Links) -> Vec<SpellReference> {
    super::creature::spell_references(entry)
        .into_iter()
        .map(|reference: Reference| {
            links
                .find_spell(&reference)
                .map_err(|reason| format!("{reference} · {reason}"))
        })
        .collect()
}

pub fn line(
    line: &str,
    caster: Caster,
    references: &[SpellReference],
    links: &dyn Links,
) -> Option<SpellLine> {
    let read = splat::content::spell_list::read(line)?;
    let mut tiles = Vec::new();
    let mut missing = Vec::new();
    for (position, item) in read.items.iter().enumerate() {
        match item_tile(position, item, caster, references.iter().flatten(), links) {
            Ok(spell) => tiles.push(spell),
            Err(name) => missing.push(name),
        }
    }
    Some(SpellLine {
        label: read.label.to_owned(),
        tiles,
        missing,
    })
}

pub fn cast_names(paragraph: &str) -> Option<Vec<&str>> {
    named_cast(paragraph).map(|(_, names)| names)
}

fn named_cast(paragraph: &str) -> Option<(&str, Vec<&str>)> {
    if spellcasting(paragraph) {
        return None;
    }
    let title = crate::design::reader::run_in_title(paragraph)?;
    let (_, rest) = paragraph.split_once(" casts ")?;
    let end = [
        ", using",
        " using",
        ", requiring",
        " requiring",
        " in response",
        " twice",
        " on ",
        ", but",
        ". ",
        ".\n",
    ]
    .iter()
    .filter_map(|stop| rest.find(stop))
    .min()
    .unwrap_or(rest.len());
    let names = rest[..end].trim().trim_end_matches('.');
    let names = names.strip_prefix("the ").unwrap_or(names);
    let names = names.strip_suffix(" spell").unwrap_or(names);
    if !names.starts_with(char::is_uppercase) {
        return None;
    }
    let mut choices: Vec<_> = alternatives(names).collect();
    if let Some((_, replacement)) = rest[end..].split_once(" can replace one ")
        && let Some((base, options)) = replacement.split_once(" with ")
        && choices
            .iter()
            .any(|name| spell_list::item_name(name).0 == base)
    {
        choices.extend(alternatives(options.split('.').next()?.trim()));
    }
    Some((title, choices))
}

fn alternatives(names: &str) -> impl Iterator<Item = &str> {
    list_items(names).into_iter().flat_map(|item| {
        let item = item.trim();
        item.strip_prefix("or ")
            .or_else(|| item.strip_prefix("and "))
            .unwrap_or(item)
            .split(" or ")
    })
}

pub fn cast_line(
    entry: &Entry,
    paragraph: &str,
    references: &[SpellReference],
    links: &dyn Links,
) -> Option<SpellLine> {
    let (title, names) = named_cast(paragraph)?;
    let sequence = super::creature::sequence_references(entry, title);
    let local: Vec<_> = sequence
        .iter()
        .filter_map(|r| links.find_spell(r).ok())
        .collect();
    let base = groups(&entry.shown_body())
        .first()
        .map_or_else(|| caster(entry, ""), |(words, _)| caster(entry, words));
    let caster = match dc_in(paragraph) {
        Some(dc) => {
            let attack = Caster::attack_in(paragraph).or(Some(dc - 8));
            numbers(entry, Some(dc), attack)
        }
        None => base,
    };
    let tiles: Vec<SpellTile> = names
        .into_iter()
        .enumerate()
        .filter_map(|(position, item)| {
            item_tile(
                position,
                &spell_list::item(item)?,
                caster,
                local.iter().chain(references.iter().flatten()),
                links,
            )
            .ok()
        })
        .collect();
    (!tiles.is_empty()).then(|| SpellLine {
        label: String::new(),
        tiles,
        missing: Vec::new(),
    })
}

/// The lists of spells in the words that a reader shows (`Entry::shown_body`).
pub fn groups(body: &str) -> Vec<(&str, Vec<&str>)> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut open = false;
    for paragraph in body.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if spellcasting(paragraph) {
            groups.push((paragraph, Vec::new()));
            open = true;
        } else if open && splat::content::spell_list::lines(paragraph).is_some() {
            if let Some((_, lists)) = groups.last_mut() {
                lists.push(paragraph);
            }
        } else {
            open = false;
        }
    }
    groups
}

#[derive(Default)]
pub struct Resolved {
    pub references: Vec<SpellReference>,
    lines: Vec<(String, Caster, SpellLine)>,
    casts: Vec<(String, Option<SpellLine>)>,
    named: Vec<(String, Vec<(usize, String)>)>,
    rolls: Vec<Chip>,
}

fn words(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c == '\\')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Resolved {
    pub fn listed(&self, printed: &str) -> Option<&SpellTile> {
        let mut matches = self
            .lines
            .iter()
            .flat_map(|(_, _, line)| &line.tiles)
            .filter(|tile| tile.printed.trim() == printed);
        let tile = matches.next()?;
        matches.next().is_none().then_some(tile)
    }

    pub fn line(&self, text: &str, caster: Caster, next: &mut usize) -> Option<&SpellLine> {
        let text = words(text);
        let at = *next
            + self.lines[*next..]
                .iter()
                .position(|(line, numbers, _)| *line == text && *numbers == caster)?;
        *next = at + 1;
        Some(&self.lines[at].2)
    }

    pub fn unlisted(&self, text: &str, shown: &[usize], links: &dyn Links) -> Vec<SpellReference> {
        let key = words(text);
        let fresh;
        let named = match self.named.iter().find(|(group, _)| *group == key) {
            Some((_, matches)) => matches,
            None => {
                fresh = links.spells_named_in(text);
                &fresh
            }
        };
        let known: std::collections::HashSet<_> = self
            .references
            .iter()
            .flatten()
            .chain(named.iter().filter(|(at, _)| shown.contains(at)))
            .map(|(_, name)| spell_name(name))
            .collect();
        self.references
            .iter()
            .filter(|reference| !matches!(reference, Ok((at, _)) if shown.contains(at)))
            .cloned()
            .chain(
                named
                    .iter()
                    .filter(|(_, name)| !known.contains(&spell_name(name)))
                    .cloned()
                    .map(Ok),
            )
            .collect()
    }

    pub fn cast(&self, paragraph: &str, next: &mut usize) -> Option<Option<&SpellLine>> {
        let paragraph = words(paragraph);
        let at = *next
            + self.casts[*next..]
                .iter()
                .position(|(text, _)| *text == paragraph)?;
        *next = at + 1;
        Some(self.casts[at].1.as_ref())
    }

    fn number(&mut self, spells: &mut SpellLine, paragraph: usize, line: usize) {
        for tile in &mut spells.tiles {
            tile.occurrence = Some(SpellOccurrence {
                paragraph,
                line,
                item: tile.item,
            });
            if let Some(save) = &mut tile.hit_or_miss {
                save.spell_occurrence = tile.occurrence;
            }
            if let Some(chip) = &mut tile.chip {
                tile.place = Some(self.rolls.len());
                chip.spell_occurrence = tile.occurrence;
                self.rolls.push(chip.clone());
            }
        }
    }
}

type Kept = Vec<(Entry, Arc<Resolved>)>;

/// The spells of the last entries that were read, until the notes change.
#[derive(Default)]
pub struct SpellCache {
    kept: std::sync::Mutex<Kept>,
    cleared: crate::design::memo::Revised<()>,
}

impl SpellCache {
    const KEEP: usize = 64;

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn revision(&self) -> crate::design::memo::Revision {
        self.cleared.revision()
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub fn resolve(entry: &Entry, links: &dyn Links) -> Arc<Resolved> {
    let Some(cache) = links.spell_cache() else {
        return Arc::new(build(entry, links));
    };
    let same = |known: &Entry| {
        known.id == entry.id && known.body == entry.body && *known.fields == *entry.fields
    };
    if let Some((_, resolved)) = cache.kept().iter().find(|(known, _)| same(known)) {
        return Arc::clone(resolved);
    }
    let resolved = Arc::new(build(entry, links));
    let mut kept = cache.kept();
    if kept.len() >= SpellCache::KEEP {
        kept.remove(0);
    }
    kept.push((entry.clone(), Arc::clone(&resolved)));
    resolved
}

fn build(entry: &Entry, links: &dyn Links) -> Resolved {
    let body = entry.shown_body();
    let mut resolved = Resolved {
        references: references(entry, links),
        rolls: crate::rolls::chips(&body),
        ..Resolved::default()
    };
    let mut lists: Option<Caster> = None;
    let mut group = String::new();
    let end_group = |group: &mut String, resolved: &mut Resolved| {
        if !group.is_empty() {
            let named = links.spells_named_in(group);
            resolved.named.push((words(group), named));
            group.clear();
        }
    };
    for (at, paragraph) in body.split("\n\n").map(str::trim).enumerate() {
        if paragraph.is_empty() {
            continue;
        }
        if spellcasting(paragraph) {
            end_group(&mut group, &mut resolved);
            lists = Some(caster(entry, paragraph));
            group.push_str(paragraph);
            continue;
        }
        if let Some(caster) = lists {
            if let Some(texts) = splat::content::spell_list::lines(paragraph) {
                for (row, text) in texts.iter().enumerate() {
                    if let Some(mut found) = line(text, caster, &resolved.references, links) {
                        resolved.number(&mut found, at, row);
                        resolved.lines.push((words(text), caster, found));
                    }
                }
                group.push_str("\n\n");
                group.push_str(paragraph);
                continue;
            }
            lists = None;
            end_group(&mut group, &mut resolved);
        }
        if cast_names(paragraph).is_some() {
            let mut found = cast_line(entry, paragraph, &resolved.references, links);
            if let Some(found) = &mut found {
                resolved.number(found, at, 0);
            }
            resolved.casts.push((words(paragraph), found));
        }
    }
    end_group(&mut group, &mut resolved);
    resolved
}

pub fn run_casts(entry: &Entry, links: &dyn Links) -> Vec<String> {
    let resolved = resolve(entry, links);
    let lines = resolved.lines.iter().map(|(_, _, line)| line);
    let casts = resolved.casts.iter().filter_map(|(_, line)| line.as_ref());
    let mut names: Vec<String> = Vec::new();
    for spell in lines.chain(casts).flat_map(|line| &line.tiles) {
        if spell.cast_on_run() && !names.contains(&spell.name) {
            names.push(spell.name.clone());
        }
    }
    names
}

pub fn ordered_actions(entry: &Entry, links: Option<&dyn Links>) -> Vec<Chip> {
    links.map_or_else(
        || crate::rolls::chips(&entry.shown_body()),
        |links| resolve(entry, links).rolls.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reader and the fight read the words that show: each daily spell has its own counter, and
    /// the save DC and the proficiency bonus are the printed ones.
    #[test]
    fn a_hidden_rule_gives_no_number() {
        use splat_campaign::encounter_run::{Participant, effect::Condition};
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        let path = "Mage.md";
        for (open, close) in [("%%", "%%"), ("<!--", "-->")] {
            let body = format!(
                "\n# Mage\n\n{open}\n\nSpellcasting. CR 13 (PB +5). It casts the following spells (spell save DC 19):\n{close}\n\nSpellcasting. The mage casts these spells (spell save DC 13):\n\n2/Day Each: Fly\n\n1/Day Each: Shield\n\nEcho. The mage casts Fireball, using the same spellcasting ability as Spellcasting.\n\nCR 5 (PB +3)\n"
            );
            let fields = "splat_id: 5b0e2f38-6a7c-4d1e-9a52-0c3f1e2d4b68\nsplat_kind: creature\nsplat_name: Mage\nsplat_creature: {size: medium, type: humanoid}\nsplat_stats: {max_hp: {value: 22}}\n";
            let note = splat::content::formats::fixture(path, fields, &body).unwrap();
            let mage = Entry::parse(path, &note).unwrap();
            let spells = resolve(&mage, &index);
            let row = Participant::new(
                "mage".into(),
                "enemies".into(),
                mage,
                &Default::default(),
                true,
            );
            let row = row.unwrap();
            let counter = |tile: &SpellTile| {
                let at = tile.occurrence?;
                let source = format!("spells {}.{}.{}", at.paragraph, at.line, at.item);
                row.conditions.iter().find_map(|condition| match condition {
                    Condition::Effect(effect) if effect.from.as_ref() == Some(&source) => {
                        Some(effect.name.clone())
                    }
                    _ => None,
                })
            };
            let tiles = spells.lines.iter().flat_map(|(_, _, line)| &line.tiles);
            let counters: Vec<_> = tiles
                .map(|tile| (tile.name.as_str(), counter(tile)))
                .collect();
            let fireball = spells.casts[0].1.as_ref().unwrap().tiles[0].chip.as_ref();
            let modifier = spells.lines[0].1.modifier;
            assert_eq!(
                (counters, &*fireball.unwrap().label, modifier),
                (
                    vec![
                        ("Fly", Some("Fly".to_owned())),
                        ("Shield", Some("Shield".to_owned()))
                    ],
                    "Fireball DC 13",
                    Some(2)
                ),
                "{open}"
            );
        }
    }

    #[test]
    fn a_list_item_gives_its_name_and_the_level_cast() {
        assert_eq!(
            item_name(" Guiding Bolt (level 2 version)"),
            ("Guiding Bolt", Some(2))
        );
        assert_eq!(
            item_name(" Shapechange (Beast or Humanoid form only, no HP)\\"),
            ("Shapechange", None)
        );
        assert_eq!(item_name("*fire bolt*"), ("fire bolt", None));
        assert!(list_line("**At Will:** Light, Mage Hand"));
        assert_eq!(item_name("** Light"), ("Light", None));
        assert_eq!(plain_label("**1/Day Each"), "1/Day Each");
        assert!(!list_line(
            "Spellcasting. The mage casts one of the following spells:"
        ));
        let body =
            "Spellcasting. It casts:\n\n<!-- SRD page 325 -->\n\nAt Will: Light\n\nBite. Hit.";
        assert_eq!(
            groups(&splat::content::uses::without_comments(body)),
            vec![("Spellcasting. It casts:", vec!["At Will: Light"])]
        );
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        let long = "1/Day: Detect Thoughts, Hold Person, Levitate, Fly, Shield, Misty Step";
        for (paragraph, tiles, counters) in [
            (
                "2/Day Each: Fly (self only, outdoors), Shield",
                &["Fly", "Shield"][..],
                &["Fly 2 of 2", "Shield 2 of 2"][..],
            ),
            ("1/Day Each (Elder Only): Fly", &["Fly"], &["Fly 1 of 1"]),
            (
                "1/Day: [[Fly]], [Levitate](spells/levitate.md)",
                &["Fly", "Levitate"],
                &["Fly or Levitate 1 of 1"],
            ),
            (
                "1/Day Each: Fly,\nShield",
                &["Fly", "Shield"],
                &["Fly 1 of 1", "Shield 1 of 1"],
            ),
            (
                long,
                &[
                    "Detect Thoughts",
                    "Hold Person",
                    "Levitate",
                    "Fly",
                    "Shield",
                    "Misty Step",
                ],
                &[
                    "Detect Thoughts or Hold Person or Levitate or Fly or Shield or Misty Step 1 of 1",
                ],
            ),
            (
                "2/Day Each: Fly\n1/Day: Fly",
                &["Fly", "Fly"],
                &["Fly 2 of 2", "Fly 1 of 1"],
            ),
        ] {
            let lines = splat::content::spell_list::lines(paragraph).expect(paragraph);
            let names: Vec<String> = lines
                .iter()
                .flat_map(|text| line(text, Caster::default(), &[], &index).unwrap().tiles)
                .map(|tile| tile.name)
                .collect();
            assert_eq!(names, tiles, "tiles of {paragraph}");
            let made = splat_campaign::encounter_run::effect::from_stat_block(paragraph);
            let words: Vec<String> = made.iter().map(|c| c.words()).collect();
            assert_eq!(words, counters, "counters of {paragraph}");
        }
        let laughter = line(
            "1/Day: Vellora’s Hideous Laughter",
            Caster::default(),
            &[],
            &index,
        )
        .unwrap();
        assert!(laughter.missing.is_empty());
        assert_eq!(laughter.tiles[0].name, "Vellora’s Hideous Laughter");
        let straight = line(
            "1/Day: Vellora's Hideous Laughter",
            Caster::default(),
            &[],
            &index,
        );
        assert!(straight.unwrap().missing.is_empty(), "either apostrophe");
        let source = splat::content::formats::fixture(
            "Vellora.md",
            "splat_id: 5b0e2f38-6a7c-4d1e-9a52-0c3f1e2d4b67\nsplat_kind: spell\nsplat_name: Vellora's Storm\nsplat_spell: {level: 5}\n",
            "",
        )
        .unwrap();
        let loaded = super::super::Loaded::new(vec![super::super::Note::from_entry(
            Entry::parse("Vellora.md", &source).unwrap(),
            source.clone(),
            super::super::Owner::Builtin,
        )]);
        let curly = line("1/Day: Vellora’s Storm", Caster::default(), &[], &loaded).unwrap();
        assert!(
            curly.missing.is_empty(),
            "a curly apostrophe finds a straight one"
        );
        assert!(spellcasting("Spellcasting (Snake Form Only). It casts:"));
        assert!(spellcasting("Innate Spellcasting. It casts:"));
        assert!(!spellcasting("Spell Turning. It reflects spells."));
        let path = "definitions/creatures/druid.md";
        let druid = Entry::parse(
            path,
            splat::content::definitions::source_file(path).unwrap(),
        )
        .unwrap();
        let numbers = caster(&druid, "Spellcasting. It casts (spell save DC 13):");
        assert_eq!((numbers.dc, numbers.attack), (Some(13), Some(5)));
        assert_eq!(numbers.modifier, Some(3));
        let shapechange = line(
            "At Will: Shapechange (Beast form only, no Concentration required)",
            numbers,
            &[],
            &index,
        )
        .unwrap();
        assert!(!shapechange.tiles[0].facts.contains("Concentration"));
        let creature_spells = |creature: &str| {
            let path = format!("definitions/creatures/{creature}.md");
            let entry = Entry::parse(
                &path,
                splat::content::definitions::source_file(&path).unwrap(),
            )
            .unwrap();
            resolve(&entry, &index)
        };
        let fact = |tile: &SpellTile, label: &str, expected: &str| {
            let matches = tile
                .display
                .facts
                .iter()
                .filter(|(key, _)| key == label)
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>();
            assert_eq!(matches, [expected], "{} {label}", tile.name);
        };
        let hag = creature_spells("green_hag");
        let disguise = hag.listed("Disguise Self (24-hour duration)").unwrap();
        fact(disguise, "This cast", "24-hour duration");
        let dryad = creature_spells("dryad");
        let words = "lasts 24 hours; ends early if the dryad casts the spell again";
        let charm = dryad.listed(&format!("Charm Monster ({words})")).unwrap();
        fact(charm, "This cast", words);
        let normal = line("At Will: Disguise Self, Invisibility", numbers, &[], &index).unwrap();
        fact(&normal.tiles[0], "Duration", "1 hour");
        fact(&normal.tiles[1], "Range", "Touch");
        fact(
            &normal.tiles[1],
            "Components",
            "V, S, M (an eyelash in gum arabic)",
        );
        let rolls = |text: &str| {
            line(text, numbers, &[], &index).unwrap().tiles[0]
                .chip
                .as_ref()
                .map(|chip| chip.concentration)
        };
        assert_eq!(rolls("1/Day: Moonbeam"), Some(true));
        assert_eq!(rolls("1/Day: Thunderwave"), Some(false));
        let druidcraft = line("At Will: Druidcraft", numbers, &[], &index).unwrap();
        assert_eq!(druidcraft.tiles[0].facts, "Cantrip · Action · 30 feet");
        assert_eq!(
            cast_names("Web Magic (Recharge 5–6). The spider casts Darkness, Faerie Fire, or Web, requiring no Material components (spell save DC 13).").unwrap(),
            ["Darkness", "Faerie Fire", "Web"]
        );
        assert_eq!(
            cast_names("Dread Shout. The wight casts Fear or Command (level 2 version), using the same spellcasting ability as Spellcasting.").unwrap(),
            ["Fear", "Command (level 2 version)"]
        );
        assert!(cast_names("Spellcasting. The mage casts one of the following spells:").is_none());
        assert!(cast_names("Multiattack. The mage makes two attacks, and it can use Spellcasting to cast Light.").is_none());
        assert_eq!(
            cast_names("Slow (Recharge 5–6). The golem casts the Slow spell, requiring no spell components (spell save DC 17).").unwrap(),
            ["Slow"]
        );
        let hellfire = "Hellfire Spellcasting (3/Day). The fiend casts Fireball (level 5 version) twice, requiring no Material components and using Charisma as the spellcasting ability (spell save DC 21).";
        assert!(!spellcasting(hellfire));
        assert_eq!(
            cast_names(hellfire).unwrap(),
            ["Fireball (level 5 version)"]
        );
        let fiend = creature_spells("pit_fiend");
        let choices = &fiend.casts[0].1.as_ref().unwrap().tiles;
        assert_eq!(
            choices
                .iter()
                .map(|t| t.printed.as_str())
                .collect::<Vec<_>>(),
            [
                "Fireball (level 5 version)",
                "Hold Monster (level 7 version)",
                "Wall of Fire"
            ]
        );
        fact(&choices[1], "Level", "7");
        fact(&choices[2], "Level", "4");
        assert_eq!(choices[1].display.printed_level, Some(5));
        for (item, tile) in choices.iter().enumerate() {
            let chip = &fiend.rolls[tile.place.unwrap()];
            assert_eq!(chip.label, format!("{} DC 21", tile.name));
            assert_eq!(chip.spell_occurrence.unwrap().item, item);
            assert_eq!(chip.concentration, item != 0);
        }
        let fireball = line("1/Day: Fireball", numbers, &[], &index).unwrap();
        assert_eq!(
            fireball.tiles[0].facts,
            "Level 3 · Action · 150 feet · 20-ft-radius sphere · half on a success"
        );
        assert!(list_line("1/Day Each (Elder Only): Fly"));
        assert!(list_line("Cantrips (at will): fire bolt, light"));
        assert!(list_line("3rd level (2 slots): fireball"));
        assert!(!list_line("**Environments:** Forest, Hill"));
        assert!(!list_line(
            "Original layout: [[../../srd-5.2.1/pages/280|page 280]]."
        ));
        assert_eq!(
            list_items(" Guiding Bolt (level 2 version), Shapechange (Beast, no HP), Light"),
            vec![
                " Guiding Bolt (level 2 version)",
                " Shapechange (Beast, no HP)",
                " Light"
            ]
        );
    }
}
