//! How a row differs from its creature, and what the table shows for a row.

use super::*;
use crate::encounter_run::party_member;
use splat::content::overrides::{Base, Change, one_condition};
use std::ops::RangeInclusive;

pub struct Stat {
    pub label: &'static str,
    pub key: &'static str,
    /// The values `Set to` takes, for a stat that can be set.
    pub set: Option<RangeInclusive<i64>>,
    pub add: RangeInclusive<i64>,
    pub of: fn(&Overrides) -> Option<Change>,
    put: fn(&mut Overrides, Option<Change>),
    pub read: fn(&Resolved) -> Option<i64>,
}

fn amount(change: Option<Change>) -> Option<i64> {
    match change? {
        Change::Add(amount) => Some(amount),
        Change::Set(_) => None,
    }
}

pub static STATS: [Stat; 6] = [
    Stat {
        label: "Maximum HP",
        key: "max_hp",
        set: Some(1..=1_000_000),
        add: -1_000_000..=1_000_000,
        of: |o| o.max_hp,
        put: |o, change| o.max_hp = change,
        read: |stats| stats.max_hp,
    },
    Stat {
        label: "AC",
        key: "armor_class",
        set: Some(0..=1000),
        add: -1000..=1000,
        of: |o| o.armor_class,
        put: |o, change| o.armor_class = change,
        read: |stats| stats.armor_class,
    },
    Stat {
        label: "Initiative bonus",
        key: "initiative_bonus",
        set: Some(-1000..=1000),
        add: -1000..=1000,
        of: |o| o.initiative_bonus,
        put: |o, change| o.initiative_bonus = change,
        read: |stats| stats.initiative_bonus,
    },
    Stat {
        label: "Attack bonus",
        key: "attack_bonus",
        set: None,
        add: -1000..=1000,
        of: |o| o.attack_bonus.map(Change::Add),
        put: |o, change| o.attack_bonus = amount(change),
        read: |_| None,
    },
    Stat {
        label: "Damage bonus",
        key: "damage_bonus",
        set: None,
        add: -1000..=1000,
        of: |o| o.damage_bonus.map(Change::Add),
        put: |o, change| o.damage_bonus = amount(change),
        read: |_| None,
    },
    Stat {
        label: "Speed",
        key: "speed",
        set: Some(0..=1000),
        add: -1000..=1000,
        of: |o| o.speed,
        put: |o, change| o.speed = change,
        read: |stats| stats.speed,
    },
];

impl Stat {
    /// `values` with this stat changed only, for a preview of one line.
    pub fn alone(&self, change: Option<Change>) -> Overrides {
        let mut values = Overrides::default();
        (self.put)(&mut values, change);
        values
    }
}

impl Encounters {
    pub fn change(&mut self, key: &str, edit: impl FnOnce(&mut Overrides)) {
        self.edit_row(key, |row| row.change(edit));
    }

    /// `None` leaves the stat as the creature has it. An `Err` is what the DM typed so far.
    pub fn change_stat(
        &mut self,
        key: &str,
        stat: &'static Stat,
        value: Option<(bool, Result<i64, String>)>,
    ) {
        let (change, typed) = match value {
            None => (None, None),
            Some((true, Ok(number))) => (Some(Change::Set(number)), None),
            Some((false, Ok(number))) => (Some(Change::Add(number)), None),
            Some((set, Err(words))) => {
                let how = if set { "set" } else { "add" };
                (None, Some(format!("{how} {words}")))
            }
        };
        self.change(key, |values| (stat.put)(values, change));
        self.type_in(key, stat.key, typed);
    }

    pub fn rename_row(&mut self, key: &str, words: &str) {
        let long = words.chars().count() > overrides::MAX_NAME;
        if !long {
            let name = (!words.trim().is_empty()).then(|| words.to_owned());
            self.change(key, |values| values.name = name);
        }
        self.type_in(key, "name", long.then(|| words.to_owned()));
    }

    pub fn toggle_condition(&mut self, key: &str, name: &str) {
        self.change(key, |values| {
            let before = values.conditions.len();
            values.conditions.retain(|c| !one_condition(c, name));
            if values.conditions.len() == before && !name.trim().is_empty() {
                values.conditions.push(name.trim().to_owned());
            }
        });
    }
}

impl Row {
    /// The link and the fold describe the same fields, including work still in the draft.
    fn more_changes(
        &self,
        values: &Overrides,
        entry: &Entry,
        initial: &Mapping,
        fault: Option<&String>,
        typed: &[(&str, &str)],
        ctx: &StateContext,
    ) -> (String, Vec<String>) {
        if values.is_empty() && initial.is_empty() && self.extra.is_empty() && typed.is_empty() {
            return Default::default();
        }
        let mut words = values.conditions.clone();
        let base = Base::of(entry, &self.side);
        let mut problems = Vec::new();
        let mut max = None;
        for stat in &STATS {
            let Some(change) = (stat.of)(values) else {
                continue;
            };
            let alone = stat.alone(Some(change));
            match alone.resolve(&base) {
                Err(error) => problems.push(error),
                Ok(now) if stat.key == "max_hp" => {
                    max = now.max_hp;
                    if let Some(value) = max.filter(|_| max == base.max_hp) {
                        words.push(format!("Maximum HP fixed at {value}"));
                    }
                }
                Ok(_) if stat.set.is_none() => words.extend(alone.table_bonuses(&base)),
                Ok(_) => {
                    for row in alone.rows(&base) {
                        let how = if row.by_hand { " by hand" } else { "" };
                        words.push(format!("{} {}{how}", row.label, row.changed));
                    }
                }
            }
        }
        if values.note.is_some() {
            words.push("Note".into());
        }
        for (field, label) in [("hp", "Starting HP"), ("temporary_hp", "Temp HP")] {
            if let Some(value) = initial.get(field).and_then(Value::as_u64) {
                words.push(format!("{label} {value}"));
            }
        }
        if let Some(group) = self.extra.get("initiative_group").and_then(Value::as_str) {
            words.push(format!("Group “{group}”"));
        }
        if let Some(error) = fault
            && !problems.contains(error)
        {
            problems.push(error.clone());
        }
        problems.extend(check::starting_fault(initial, max));
        if let Some(loot) = &values.loot {
            words.push("Loot".into());
            match crate::loot_editor::missing_in(ctx, loot).as_slice() {
                [] => (),
                [key] => problems.push(format!("no table {key}")),
                keys => problems.push(format!("no tables {}", keys.join(", "))),
            }
        }
        for &(row, field) in typed {
            if row != self.key {
                continue;
            }
            let label = match field {
                "name" | "side" | "changed side" | "count" | "max_hp" => continue,
                "hp" => "Starting HP",
                "temporary_hp" => "Temp HP",
                "quantity" => "loot quantity",
                ROLL => {
                    problems.push("Pending roll".into());
                    continue;
                }
                _ => STATS
                    .iter()
                    .find(|s| s.key == field)
                    .map_or(field, |s| s.label),
            };
            problems.push(format!("Finish {label}"));
        }
        words.extend(problems.iter().cloned());
        (words.join(" · "), problems)
    }
}

pub fn max_hp(entry: &Entry, changed: Option<&Resolved>) -> Option<i64> {
    changed.map_or_else(|| entry.stat("max_hp"), |changed| changed.max_hp)
}

/// The HP that a creature starts a fight with, as [`Encounters::start`] gives it.
#[derive(Clone, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct StartHp {
    max: Option<i64>,
    /// HP and temporary HP of the row, else of the creature's note.
    own: [Option<i64>; 2],
    party: bool,
    /// The player that Party gives HP to, and whether it gives the temporary HP too.
    player: Option<(Uuid, bool)>,
}

impl StartHp {
    /// `max`: with the changes of the row. `changed`: the row has a maximum of its own, which takes
    /// the place of the HP in the note. `initial`: what the row says.
    pub(super) fn of(entry: &Entry, max: Option<i64>, changed: bool, initial: &Mapping) -> Self {
        let row = |field: &str| initial.get(field)?.as_i64();
        let note = |field: &str| entry.fields.get("splat_initial")?.get(field)?.as_i64();
        let hp = row("hp").or_else(|| note("hp").filter(|_| !changed));
        let temp = row("temporary_hp");
        let party = party_member(entry);
        // Two rows that differ only in a zero start the same.
        let extra = temp.or_else(|| note("temporary_hp")).filter(|n| *n > 0);
        Self {
            max,
            own: [hp.or(max), extra],
            party,
            player: (party && row("hp").is_none()).then_some((entry.id, temp.is_none())),
        }
    }

    /// The maximum alone, where nothing knows what Party gives.
    pub(super) fn most(entry: &Entry) -> Self {
        let max = entry.stat("max_hp");
        Self {
            max,
            own: [max, None],
            party: party_member(entry),
            player: None,
        }
    }

    /// HP and temporary HP. Party decides for a player that it knows.
    pub(super) fn now(&self, carry: &Carry) -> [Option<i64>; 2] {
        let [hp, temp] = self.own;
        let given = self.player.and_then(|(id, both)| {
            let ([hp, temp], _) = carry.hp(id, self.max)?;
            Some([hp, temp.filter(|_| both)])
        });
        let [now, extra] = given.unwrap_or_default();
        [now.or(hp), extra.or(temp)]
    }

    /// `None` without a maximum.
    pub fn words(&self, carry: &Carry) -> Option<String> {
        let max = self.max?;
        let [hp, temp] = self.now(carry);
        let mut text = match hp.filter(|hp| *hp != max) {
            Some(hp) => design::fraction(hp, max),
            None if self.party => format!("{max} max"),
            None => max.to_string(),
        };
        if let Some(temp) = temp.filter(|n| *n > 0) {
            text.push_str(&format!(" {}", design::temp_hp_text(temp)));
        }
        Some(text)
    }
}

pub const HP_NOT_SET: &str = "HP not set";

/// CR, XP, HP and AC, in that order.
pub(super) fn stat_facts(
    entry: &Entry,
    changed: Option<&Resolved>,
    hp: Option<String>,
) -> Vec<String> {
    let challenge = crate::library::presentation::challenge_text(entry);
    let cr = challenge.and_then(|text| text.split_whitespace().next());
    let xp = cr.and(challenge).and_then(content::challenge::xp);
    let ac = changed.map_or_else(|| entry.stat("armor_class"), |changed| changed.armor_class);
    let hp = match hp {
        Some(hp) => format!("HP {hp}"),
        None => format!("{} {HP_NOT_SET}", icons::WARN),
    };
    cr.map(|cr| format!("CR {cr}"))
        .into_iter()
        .chain(xp.map(crate::difficulty::xp_words))
        .chain([hp])
        .chain(ac.map(|ac| format!("AC {ac}")))
        .collect()
}

/// A stat in a line of facts, with its colour. `Bloodied` stands out.
pub type Fact = (String, crate::design::Color, bool);

pub fn fact(words: &str) -> Fact {
    let color = if words.ends_with(HP_NOT_SET) {
        colors().result.warning
    } else {
        colors().muted
    };
    (words.replace(' ', "\u{a0}"), color, words == "Bloodied")
}

pub fn side_fact(side: &str) -> Fact {
    let icon = match side.trim() {
        "party" => icons::PARTY,
        "enemies" => icons::ENCOUNTERS,
        _ => icons::GROUP,
    };
    let side = design::reader::human_label(side.trim());
    (format!("{icon} {side}"), colors().muted, false)
}

#[derive(Clone)]
pub enum RowRepair {
    World(Uuid),
    Library(PathBuf),
}

/// Why a row has no creature.
pub struct Gone {
    pub words: String,
    pub error: bool,
    /// The file to repair, and the page that opens it.
    pub repair: Option<RowRepair>,
    pub check_packages: bool,
}

pub struct RowLine {
    pub key: String,
    pub name: String,
    /// The displayed owner of an edit, including the row for repeated names.
    pub owner: String,
    pub base: String,
    pub file: Option<String>,
    pub creature: Option<Uuid>,
    pub level: Option<u64>,
    pub count: u64,
    pub can_repeat: bool,
    pub count_limit: u64,
    pub party: bool,
    /// A roster row of a creature, not of a party member: `Make it yours` fits it.
    pub own: Option<bool>,
    pub needs_cr: bool,
    pub facts: Vec<Fact>,
    pub gone: Option<Gone>,
    pub changed: Option<String>,
    pub problems: Vec<String>,
    /// What is wrong with its changes.
    pub fault: Option<String>,
}

impl RowLine {
    fn named(lines: impl Iterator<Item = Self>) -> Vec<Self> {
        let mut lines: Vec<_> = lines.collect();
        let mut counts = HashMap::new();
        for line in &lines {
            *counts
                .entry((line.name.clone(), line.file.clone()))
                .or_insert(0) += 1;
        }
        for (at, line) in lines.iter_mut().enumerate() {
            if counts[&(line.name.clone(), line.file.clone())] > 1 {
                line.owner = format!("{} (row {})", line.name, at + 1);
            }
        }
        lines
    }

    pub fn choice_name(&self) -> String {
        crate::library::presentation::list_subtitle(&self.owner, self.file.as_deref())
    }

    pub fn title(&self) -> String {
        if self.count > 1 && self.gone.is_some() {
            format!("{} × {}", self.count, self.owner)
        } else {
            self.owner.clone()
        }
    }
}

impl Snapshot {
    fn row_line(
        &self,
        row: &Row,
        group: &str,
        open: bool,
        (live, sync, carry): (Option<&Party>, bool, &Carry),
        typed: &[(&str, &str)],
        ctx: &StateContext,
    ) -> RowLine {
        let catalogue = &self.catalogue;
        let entry = row.entry(catalogue);
        let creature = entry.and_then(|entry| self.creature(entry.id));
        let base_side = row.base_side(group);
        let values = Overrides::parse(&row.overrides);
        let resolved = entry.zip(values.as_ref().ok()).and_then(|(entry, values)| {
            (!values.is_empty()).then(|| values.resolve_for(entry, base_side))
        });
        let fault = match (&values, &resolved) {
            (Err(error), _) | (_, Some(Err(error))) => Some(error.clone()),
            _ => None,
        };
        let side = row.side_now(group);
        let mut facts = Vec::new();
        if !group.is_empty() || side != "enemies" {
            facts.push(side_fact(side));
        }
        let none = Mapping::new();
        let initial = self.starting(row, sync).unwrap_or(&none);
        let line = live.zip(creature).and_then(|(party, creature)| {
            let sheet = party.sheet(creature.character.as_deref()?)?;
            let changed_ac = values.as_ref().is_ok_and(|v| v.armor_class.is_some());
            Some(party.sheet_line(sheet, changed_ac))
        });
        if let Some(line) = line {
            facts.extend(line.split(" · ").map(fact));
        } else if let Some(entry) = entry.filter(|_| creature.is_some()) {
            let stats = resolved.as_ref().and_then(|stats| stats.as_ref().ok());
            let changed = values.as_ref().is_ok_and(|values| values.max_hp.is_some());
            let hp = StartHp::of(entry, max_hp(entry, stats), changed, initial).words(carry);
            let stats = stat_facts(entry, stats, hp);
            facts.extend(stats.iter().map(|words| fact(words)));
        }
        let name = row.name(self);
        let file = row.file(self);
        if entry.is_some() && file.is_none() {
            let source = creature.and_then(|creature| creature.source.as_deref());
            facts.extend(source.map(fact));
        }
        let gone = row.missing_creature(catalogue).map(|reference| {
            let note = catalogue.unreadable_ref(reference);
            let world = note.and_then(|note| catalogue.world_copy(note));
            let deleted = note.is_none() && self.known_names.contains_key(&reference.label());
            Gone {
                words: match note {
                    Some(note) if note.copies == 1 => note.word.clone(),
                    Some(note) if world.is_some() => {
                        crate::world::IdentityNoun::Note.warning(note.copies)
                    }
                    Some(note) => crate::world::IdentityNoun::Entry.warning(note.copies),
                    None if deleted => check::NOT_FOUND.into(),
                    None => "Not in this campaign’s packages.".into(),
                },
                error: check::unreadable(note),
                repair: note.map(|note| {
                    if let Some(id) = world {
                        RowRepair::World(id)
                    } else {
                        RowRepair::Library(note.path.clone())
                    }
                }),
                check_packages: note.is_none() && !deleted,
            }
        });
        let npc_name = row.npc_id().is_some()
            && row.overrides.len() == 1
            && row.overrides.contains_key("name");
        let (more, problems) = entry
            .zip(values.as_ref().ok())
            .map(|(entry, values)| {
                row.more_changes(values, entry, initial, fault.as_ref(), typed, ctx)
            })
            .unwrap_or_default();
        let mut changed = (!more.is_empty()).then_some(more);
        if let Some(entry) = entry.filter(|_| !open && !row.overrides.is_empty()) {
            if row.overrides.contains_key("name") {
                let original = format!("as {}", entry.name);
                if !npc_name && row.overrides.len() == 1 && changed.is_none() {
                    changed = Some(original);
                } else {
                    facts.push(fact(&original));
                }
            }
            if !npc_name && changed.is_none() {
                changed = Some("Changed".into());
            }
        }
        let indexed = entry.and_then(|entry| catalogue.entries.get(&entry.id));
        let own = creature
            .filter(|creature| !creature.party)
            .zip(indexed)
            .map(|(_, indexed)| indexed.private);
        let fault = fault.or_else(|| {
            row.party_slot.as_ref().map(|slot| {
                format!("Party slot “{slot}”. Edit this row in Library → Made for this campaign.")
            })
        });
        let can_repeat = creature.is_some_and(|c| row.can_repeat(c));
        // Unavailable group members still have an editable count. A linked
        // person with a bad count can only move down towards one.
        let count_limit = if can_repeat || !group.is_empty() && row.npc_id().is_none() {
            content::encounter_group::MAX_COUNT
        } else {
            row.number()
        };
        RowLine {
            key: row.key.clone(),
            base: row.base_name(self),
            owner: name.clone(),
            name,
            file: file.map(str::to_owned),
            creature: entry.map(|entry| entry.id),
            level: entry.and_then(|entry| self.scale.level(entry)).flatten(),
            count: row.number(),
            can_repeat,
            count_limit,
            party: row_count::is_party(side),
            needs_cr: own.is_some()
                && entry.is_some_and(|entry| crate::difficulty::creature_xp(entry).is_none()),
            own,
            facts,
            gone,
            changed,
            problems,
            fault,
        }
    }
}

impl Encounters {
    /// The roster as the page shows it. `live`: the sheets of a connected party.
    pub fn roster_lines(&self, ctx: &StateContext, live: Option<&Party>) -> Vec<RowLine> {
        let (Some(snapshot), Some(draft)) = (&self.snapshot, &self.open.draft) else {
            return Vec::new();
        };
        let live = live.filter(|_| draft.more.combat_sync);
        let copy_at = self.copy_target();
        let mut characters = BTreeSet::new();
        let mut people = Npcs::default();
        let typed: Vec<_> = draft
            .typed_fields(draft.more.combat_sync.then_some(snapshot))
            .collect();
        let lines = draft.rows.iter().map(|row| {
            let mut line = snapshot.row_line(
                row,
                "",
                self.open.expanded.as_ref() == Some(&row.key),
                (live, draft.more.combat_sync, &self.carry),
                &typed,
                ctx,
            );
            line.fault = row.npc_fault(&mut people, snapshot).or(line.fault);
            let linked = |id| snapshot.creature(id).is_some_and(|c| c.linked);
            if let Some(id) = line.creature.filter(|id| linked(*id)) {
                let name = &line.name;
                if !characters.insert(id) {
                    line.fault = Some(format!(
                        "{name} is already in this fight. Remove the extra row."
                    ));
                } else if line.count > 1 {
                    line.fault = Some(format!(
                        "Set the count for {name} to 1. A character can only join once."
                    ));
                }
            }
            if matches!(&copy_at, Some(CopyTo::Row(key)) if *key == row.key) {
                let words = ("Copy goes here".to_owned(), colors().accent, false);
                line.facts.insert(0, words);
            }
            line
        });
        RowLine::named(lines)
    }

    pub fn member_lines(&self, ctx: &StateContext, group: Uuid) -> Vec<RowLine> {
        let (Some(snapshot), Some(group)) = (&self.snapshot, self.group(group)) else {
            return Vec::new();
        };
        let typed: Vec<_> = group.typed_fields(None).collect();
        let mut people = Npcs::default();
        let lines = group.rows.iter().enumerate().map(|(at, row)| {
            let mut line = snapshot.row_line(
                row,
                &group.more.side,
                self.open.expanded.as_ref() == Some(&row.key),
                (None, false, &self.carry),
                &typed,
                ctx,
            );
            let number = || group.lines().get(at).copied();
            let words = |cause: &str| member_fault(&line.name, Some(&line.base), number(), cause);
            let gone = line.gone.as_ref().map(|gone| words(&gone.words));
            let fault = line.fault.as_deref().map(words);
            if let (Some(gone), Some(words)) = (&mut line.gone, gone) {
                gone.words = words;
            }
            line.fault = row.npc_fault(&mut people, snapshot).or(fault);
            line
        });
        RowLine::named(lines)
    }
}
