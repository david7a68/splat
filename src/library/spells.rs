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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Casting {
    pub rolls: Caster,
    waived: Waiver,
    self_only: bool,
    hours: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Waiver {
    #[default]
    None,
    Material,
    SomaticAndMaterial,
    All,
}

impl Casting {
    fn new(rolls: Caster, paragraph: &str) -> Self {
        let lower = paragraph.to_ascii_lowercase();
        let waived = if lower.contains("no spell components") {
            Waiver::All
        } else if lower.contains("no somatic or material components") {
            Waiver::SomaticAndMaterial
        } else if lower.contains("no material components") {
            Waiver::Material
        } else {
            Waiver::None
        };
        Self {
            rolls,
            waived,
            self_only: lower.contains(" on itself"),
            hours: lower
                .split_once("duration is ")
                .and_then(|(_, rest)| hours(rest.split('.').next()?)),
        }
    }

    fn apply(
        self,
        item: &Item<'_>,
        display: &mut reader::SpellDisplay,
        concentration: bool,
    ) -> bool {
        let mut note = item.note.unwrap_or_default();
        let lower = note.to_ascii_lowercase();
        let waive_concentration = lower.contains("no concentration");
        let mut set = |key: &str, value: String| {
            if let Some((_, current)) = display.facts.iter_mut().find(|(name, _)| name == key) {
                *current = value;
            } else {
                display.facts.push((key.into(), value));
            }
        };
        if waive_concentration {
            set("Concentration", "No".into());
        }
        if self.self_only || lower == "self only" || lower.starts_with("self only,") {
            set("Range", "Self".into());
            if lower.starts_with("self only") {
                note = note["self only".len()..]
                    .trim_start_matches(',')
                    .trim_start();
                note = note.strip_prefix("and ").unwrap_or(note);
            }
        }
        let (first, rest) = note.split_once(';').unwrap_or((note, ""));
        let first = first.to_ascii_lowercase();
        let duration = first
            .strip_suffix("-hour duration")
            .and_then(|n| n.parse().ok())
            .or_else(|| first.strip_prefix("lasts ").and_then(hours));
        if let Some(n) = duration.or(self.hours) {
            set(
                "Duration",
                if n == 1 {
                    "1 hour".into()
                } else {
                    format!("{n} hours")
                },
            );
            if duration.is_some() {
                note = rest.trim_start();
            }
        }
        if !note.is_empty()
            && !item
                .level
                .is_some_and(|level| lower == format!("level {level} version"))
        {
            set("This cast", note.into());
        }
        if self.waived != Waiver::None
            && let Some((_, components)) = display
                .facts
                .iter_mut()
                .find(|(key, _)| key == "Components")
        {
            let codes = components.split(" (").next().unwrap_or_default();
            let kept = codes
                .split(", ")
                .filter(|code| match self.waived {
                    Waiver::Material => *code != "M",
                    Waiver::SomaticAndMaterial => !matches!(*code, "S" | "M"),
                    Waiver::All => false,
                    Waiver::None => true,
                })
                .collect::<Vec<_>>()
                .join(", ");
            *components = if kept.is_empty() { "None".into() } else { kept };
        }
        concentration && !waive_concentration
    }
}

fn hours(words: &str) -> Option<u32> {
    let (number, unit) = words.split_once(' ')?;
    match unit {
        "hour" | "hours" => number.parse().ok(),
        _ => None,
    }
}

pub fn caster(entry: &Entry, spellcasting: &str) -> Casting {
    let data = super::creature::feature(entry, "spellcasting")
        .and_then(|v| v.get("save_dc"))
        .and_then(serde_yaml_ng::Value::as_i64);
    let dc = data.or(dc_in(spellcasting));
    let rolls = numbers(
        entry,
        dc,
        Caster::attack_in(spellcasting).or(dc.map(|dc| dc - 8)),
    );
    Casting::new(rolls, spellcasting)
}

fn numbers(entry: &Entry, dc: Option<i64>, attack: Option<i64>) -> Caster {
    let proficiency = entry.body.split_once("PB +").and_then(|(_, rest)| {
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
    {
        let fact = |name: &str| {
            display
                .facts
                .iter()
                .find(|(label, _)| label == name)
                .map(|(_, value)| value.clone())
        };
        facts.extend(fact("Casting time"));
        let range = fact("Range");
        let area = crate::rolls::area(&text.to_lowercase()).filter(|_| {
            chip.is_some() && !range.as_deref().is_some_and(|range| range.contains('('))
        });
        facts.extend(range);
        if let Some(area) = area {
            display.facts.push(("Area".into(), area.clone()));
            facts.push(area);
        }
        if concentration {
            facts.push("Concentration".to_owned());
        }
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
    casting: Casting,
    item: usize,
) -> SpellTile {
    let name = listed.name;
    let caster = casting.rolls;
    let text = crate::note_editor::comments::without_comments(spell.description).into_owned();
    let level = spell.level();
    let cast = listed.level.or(level);
    let mut rolls = level
        .zip(cast)
        .into_iter()
        .flat_map(|(level, cast)| spell_rolls(name, &text, level, cast, &caster));
    let chip = rolls.next().and_then(|link| Chip::new(link, text.clone()));
    let hit_or_miss = rolls.next().and_then(|link| Chip::new(link, text.clone()));
    let mut display = reader::SpellDisplay::new(&spell, builtin);
    let concentration = casting.apply(listed, &mut display, spell.concentration());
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
    caster: Casting,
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
    caster: Casting,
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
    let base = groups(&entry.body)
        .first()
        .map_or_else(|| caster(entry, ""), |(words, _)| caster(entry, words));
    let rolls = match dc_in(paragraph) {
        Some(dc) => numbers(
            entry,
            Some(dc),
            Caster::attack_in(paragraph).or(Some(dc - 8)),
        ),
        None => base.rolls,
    };
    let caster = Casting::new(rolls, paragraph);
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

pub fn aside(paragraph: &str) -> bool {
    paragraph.starts_with("<!--") && paragraph.ends_with("-->") && !paragraph[4..].contains("<!--")
}

pub fn groups(body: &str) -> Vec<(&str, Vec<&str>)> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut open = false;
    for paragraph in body.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if spellcasting(paragraph) {
            groups.push((paragraph, Vec::new()));
            open = true;
        } else if open && aside(paragraph) {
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
    lines: Vec<(String, Casting, SpellLine)>,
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

    pub fn line(&self, text: &str, caster: Casting, next: &mut usize) -> Option<&SpellLine> {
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

pub struct SpellCache {
    kept: std::sync::Mutex<Vec<(Kept, Arc<Resolved>)>>,
    revision: crate::design::memo::Revision,
}

impl Default for SpellCache {
    fn default() -> Self {
        Self {
            kept: std::sync::Mutex::default(),
            revision: crate::design::memo::Revised::new(()).revision(),
        }
    }
}

struct Kept {
    id: uuid::Uuid,
    body: splat::content::SharedText,
    fields: splat::content::Fields,
}

impl Kept {
    fn of(entry: &Entry) -> Self {
        Self {
            id: entry.id,
            body: entry.body.clone(),
            fields: entry.fields.clone(),
        }
    }

    fn is(&self, entry: &Entry) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        super::view::entry_work(super::view::EntryWork::Compare);
        self.id == entry.id && self.body == entry.body && *self.fields == *entry.fields
    }
}

impl SpellCache {
    const KEEP: usize = 64;

    pub(crate) fn clear(&mut self) {
        self.kept
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.revision = crate::design::memo::Revised::new(()).revision();
    }

    pub fn revision(&self) -> crate::design::memo::Revision {
        self.revision
    }

    fn get(&self, entry: &Entry) -> Option<Arc<Resolved>> {
        let kept = self
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.iter()
            .find(|(known, _)| known.is(entry))
            .map(|(_, resolved)| Arc::clone(resolved))
    }

    fn keep(&self, entry: &Entry, resolved: &Arc<Resolved>) {
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.len() >= Self::KEEP {
            kept.remove(0);
        }
        kept.push((Kept::of(entry), Arc::clone(resolved)));
    }
}

pub fn resolve(entry: &Entry, links: &dyn Links) -> Arc<Resolved> {
    let Some(cache) = links.spell_cache() else {
        return Arc::new(build(entry, links));
    };
    if let Some(resolved) = cache.get(entry) {
        return resolved;
    }
    let resolved = Arc::new(build(entry, links));
    cache.keep(entry, &resolved);
    resolved
}

fn build(entry: &Entry, links: &dyn Links) -> Resolved {
    #[cfg(any(test, feature = "test-support"))]
    super::view::entry_work(super::view::EntryWork::Resolve);
    let mut resolved = Resolved {
        references: references(entry, links),
        rolls: crate::rolls::chips(&entry.body),
        ..Resolved::default()
    };
    let mut lists: Option<Casting> = None;
    let mut group = String::new();
    let end_group = |group: &mut String, resolved: &mut Resolved| {
        if !group.is_empty() {
            let named = links.spells_named_in(group);
            resolved.named.push((words(group), named));
            group.clear();
        }
    };
    for (at, paragraph) in entry.body.split("\n\n").map(str::trim).enumerate() {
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
            if aside(paragraph) {
                continue;
            }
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
        || crate::rolls::chips(&entry.body),
        |links| resolve(entry, links).rolls.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counting<'a> {
        index: &'a crate::lookup::ContentIndex,
        cache: Option<SpellCache>,
        index_cache: bool,
        lookups: std::cell::Cell<usize>,
    }

    impl Links for Counting<'_> {
        fn find(&self, reference: &Reference) -> Option<(usize, String)> {
            self.lookups.set(self.lookups.get() + 1);
            self.index.find(reference)
        }
        fn find_spell(&self, reference: &Reference) -> Result<(usize, String), &'static str> {
            self.lookups.set(self.lookups.get() + 1);
            self.index.find_spell(reference)
        }
        fn spells_named_in(&self, text: &str) -> Vec<(usize, String)> {
            self.lookups.set(self.lookups.get() + 1);
            self.index.spells_named_in(text)
        }
        fn spell_named(&self, name: &str) -> Option<(usize, String)> {
            self.lookups.set(self.lookups.get() + 1);
            self.index.spell_named(name)
        }
        fn entry(&self, index: usize) -> Option<&Entry> {
            Links::entry(self.index, index)
        }
        fn is_builtin(&self, index: usize) -> bool {
            self.index.is_builtin(index)
        }
        fn spell_cache(&self) -> Option<&SpellCache> {
            if self.index_cache {
                return Links::spell_cache(self.index);
            }
            self.cache.as_ref()
        }
        fn revision(&self) -> crate::design::memo::Revision {
            Links::revision(self.index)
        }
    }

    #[test]
    fn an_unchanged_frame_resolves_no_spell_again() {
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        let path = "definitions/creatures/druid.md";
        let druid = Entry::parse(
            path,
            splat::content::definitions::source_file(path).unwrap(),
        )
        .unwrap();
        let mut kept = Counting {
            index: &index,
            cache: Some(SpellCache::default()),
            index_cache: false,
            lookups: std::cell::Cell::new(0),
        };
        let first = resolve(&druid, &kept);
        let once = kept.lookups.get();
        assert!(once > 0);
        let second = resolve(&druid, &kept);
        assert_eq!(
            kept.lookups.get(),
            once,
            "the second frame looks nothing up"
        );
        assert_eq!(first.rolls, second.rolls);
        let mut draft = druid.clone();
        draft.body = format!("{}\n\nA line the DM added.", draft.body).into();
        resolve(&draft, &kept);
        assert_eq!(
            kept.lookups.get(),
            2 * once,
            "a changed text resolves again"
        );
        let mut harder = druid.clone();
        let dc = harder
            .fields
            .get_mut("splat_rule")
            .and_then(|v| v.get_mut("parameters"))
            .and_then(|v| v.get_mut("features"))
            .and_then(|v| v.get_mut("spellcasting"))
            .and_then(|v| v.get_mut("save_dc"))
            .unwrap();
        *dc = 19.into();
        let resolved = resolve(&harder, &kept);
        assert_eq!(kept.lookups.get(), 3 * once, "changed fields resolve again");
        assert!(
            resolved
                .rolls
                .iter()
                .any(|chip| chip.label == "Entangle DC 19")
        );
        kept.cache.as_mut().unwrap().clear();
        resolve(&druid, &kept);
        assert_eq!(
            kept.lookups.get(),
            4 * once,
            "a cleared cache resolves again"
        );
        let through_index = Counting {
            index: &index,
            cache: None,
            index_cache: true,
            lookups: std::cell::Cell::new(0),
        };
        resolve(&druid, &through_index);
        let first = through_index.lookups.get();
        resolve(&druid, &through_index);
        assert_eq!(
            through_index.lookups.get(),
            first,
            "the content index keeps it"
        );
        let fresh = Counting {
            index: &index,
            cache: None,
            index_cache: false,
            lookups: std::cell::Cell::new(0),
        };
        resolve(&druid, &fresh);
        resolve(&druid, &fresh);
        assert_eq!(fresh.lookups.get(), 2 * once);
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
            groups(body),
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
                .flat_map(|text| line(text, Casting::default(), &[], &index).unwrap().tiles)
                .map(|tile| tile.name)
                .collect();
            assert_eq!(names, tiles, "tiles of {paragraph}");
            let made = splat_campaign::encounter_run::effect::from_stat_block(paragraph);
            let words: Vec<String> = made.iter().map(|c| c.words()).collect();
            assert_eq!(words, counters, "counters of {paragraph}");
        }
        let laughter = line(
            "1/Day: Vellora’s Hideous Laughter",
            Casting::default(),
            &[],
            &index,
        )
        .unwrap();
        assert!(laughter.missing.is_empty());
        assert_eq!(laughter.tiles[0].name, "Vellora’s Hideous Laughter");
        let straight = line(
            "1/Day: Vellora's Hideous Laughter",
            Casting::default(),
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
        let loaded = super::super::Loaded {
            notes: vec![super::super::Note::from_entry(
                Entry::parse("Vellora.md", &source).unwrap(),
                source.clone(),
                super::super::Owner::Builtin,
            )]
            .into(),
            ..Default::default()
        };
        let curly = line("1/Day: Vellora’s Storm", Casting::default(), &[], &loaded).unwrap();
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
        assert_eq!(
            (numbers.rolls.dc, numbers.rolls.attack),
            (Some(13), Some(5))
        );
        assert_eq!(numbers.rolls.modifier, Some(3));
        let shapechange = line(
            "At Will: Shapechange (Beast form only, no Concentration required)",
            numbers,
            &[],
            &index,
        )
        .unwrap();
        assert!(!shapechange.tiles[0].facts.contains("Concentration"));
        assert!(
            shapechange.tiles[0]
                .display
                .facts
                .contains(&("Concentration".into(), "No".into()))
        );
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
        fact(disguise, "Duration", "24 hours");
        let invisible = hag
            .listed("Invisibility (self only, and the hag leaves no tracks while Invisible)")
            .unwrap();
        fact(invisible, "Range", "Self");
        fact(
            invisible,
            "This cast",
            "the hag leaves no tracks while Invisible",
        );
        fact(invisible, "Components", "V, S");
        assert!(invisible.facts.contains(" · Self · Concentration"));
        let owl = creature_spells("giant_owl");
        fact(owl.listed("Clairvoyance").unwrap(), "Components", "None");
        let naga = creature_spells("guardian_naga");
        fact(naga.listed("Clairvoyance").unwrap(), "Components", "V");
        let dryad = creature_spells("dryad");
        let charm = dryad
            .listed("Charm Monster (lasts 24 hours; ends early if the dryad casts the spell again)")
            .unwrap();
        fact(charm, "Duration", "24 hours");
        fact(
            charm,
            "This cast",
            "ends early if the dryad casts the spell again",
        );
        let normal = line("At Will: Disguise Self, Invisibility", numbers, &[], &index).unwrap();
        fact(&normal.tiles[0], "Duration", "1 hour");
        fact(&normal.tiles[1], "Range", "Touch");
        fact(
            &normal.tiles[1],
            "Components",
            "V, S, M (an eyelash in gum arabic)",
        );
        let spells = line(
            "At Will: Prestidigitation, Confusion, Lightning Bolt (level 7 version)",
            numbers,
            &[],
            &index,
        )
        .unwrap();
        let [trick, confusion, bolt] = spells.tiles.as_slice() else {
            panic!("all three spells resolve")
        };
        assert!(trick.display.description.contains("**Minor Creation.**"));
        assert!(
            confusion
                .display
                .description
                .contains("| 1d10 | Behavior for the Turn |")
        );
        assert!(
            bolt.display
                .description
                .contains("**Using a Higher-Level Spell Slot.**")
        );
        assert!(bolt.display.facts.contains(&("Level".into(), "7".into())));
        assert_eq!(bolt.base_level, Some(3));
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
        let path = "definitions/creatures/adult_white_dragon.md";
        let dragon = Entry::parse(
            path,
            splat::content::definitions::source_file(path).unwrap(),
        )
        .unwrap();
        let presence = dragon
            .body
            .split("\n\n")
            .find(|paragraph| paragraph.starts_with("Frightful Presence."))
            .unwrap();
        let fear = cast_line(&dragon, presence, &[], &index).unwrap();
        assert_eq!(fear.tiles[0].chip.as_ref().unwrap().label, "Fear DC 14");
        let order: Vec<String> = ordered_actions(&dragon, Some(&index))
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert_eq!(
            order.last().map(String::as_str),
            Some("Fear DC 14"),
            "{order:?}"
        );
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
        let fireball = cast_line(&dragon, hellfire, &[], &index).unwrap();
        fact(&fireball.tiles[0], "Components", "V, S");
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
        fact(&choices[1], "Components", "V, S");
        fact(&choices[2], "Level", "4");
        assert_eq!(choices[1].display.printed_level, Some(5));
        for (item, tile) in choices.iter().enumerate() {
            let chip = &fiend.rolls[tile.place.unwrap()];
            assert_eq!(chip.label, format!("{} DC 21", tile.name));
            assert_eq!(chip.spell_occurrence.unwrap().item, item);
            assert_eq!(chip.concentration, item != 0);
        }
        let imp = creature_spells("imp");
        let invisibility = imp
            .casts
            .iter()
            .find_map(|(_, line)| line.as_ref())
            .unwrap();
        fact(&invisibility.tiles[0], "Range", "Self");
        fact(&invisibility.tiles[0], "Components", "None");
        let vampire = creature_spells("vampire");
        let charm = vampire
            .casts
            .iter()
            .filter_map(|(_, line)| line.as_ref())
            .flat_map(|line| &line.tiles)
            .find(|tile| tile.name == "Charm Person")
            .unwrap();
        fact(charm, "Duration", "24 hours");
        for (creature, spell) in [
            ("stone_golem", "Slow DC 17"),
            ("pit_fiend", "Fireball DC 21"),
        ] {
            let path = format!("definitions/creatures/{creature}.md");
            let entry = Entry::parse(
                &path,
                splat::content::definitions::source_file(&path).unwrap(),
            )
            .unwrap();
            let order: Vec<String> = ordered_actions(&entry, Some(&index))
                .into_iter()
                .map(|c| c.label)
                .collect();
            assert!(
                order.iter().any(|label| label == spell),
                "{creature}: {order:?}"
            );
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
