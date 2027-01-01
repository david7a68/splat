//! What stops a save or a start, in words for the DM.

use super::*;
use splat::content::layout::Flag;
use splat::content::links::Inside;
use splat::content::list_formats::{self, UnreadGroupMember};

#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub words: String,
    /// `Info` for something the DM did not fill in yet.
    pub tone: Tone,
    pub at: At,
}

#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Note,
    Empty,
    BelongsTo,
    Group(Uuid),
    Row(String),
    /// A row whose creature is gone: another one can take its place.
    Replace(String),
}

impl From<String> for Fault {
    fn from(words: String) -> Self {
        Self {
            words,
            tone: Tone::Error,
            at: At::Note,
        }
    }
}

impl Fault {
    fn missing(words: &str, at: At) -> Self {
        Self {
            words: words.into(),
            tone: Tone::Info,
            at,
        }
    }
}

fn worst(faults: impl IntoIterator<Item = Fault>) -> Option<Fault> {
    faults.into_iter().min_by_key(|fault| match fault.tone {
        Tone::Error => 0,
        Tone::Warning => 1,
        _ => 2,
    })
}

const REPAIR: &str = "Repair this encounter in Library → Made for this campaign.";
pub const PARTY_SOURCE: &str = "Party members come from the sheets Splat saved last.";
pub(super) const NOT_FOUND: &str = "Not found. Its package entry was deleted.";
const LINKED_CAUSE: &str = "it is a character, so it joins from the roster";
pub(crate) const EDIT_GROUP: &str = "Edit group";
pub(crate) const PACKAGES_LINK: &str = "Open Campaign packages";
pub const NO_MAX_HP_CAUSE: &str = "it has no maximum HP. Set it with this member’s Edit button";

/// A roster line that Splat could not read.
#[derive(Clone, Debug)]
pub struct RosterFault {
    pub name: String,
    pub line: usize,
    pub problem: String,
    /// The table row it stands before.
    pub before: usize,
}

impl RosterFault {
    pub fn words(&self) -> String {
        let cause = content::layout::cause_words(&self.problem);
        let cause = cause.trim().trim_end_matches('.');
        format!("{} · line\u{a0}{}: {cause}.", self.name, self.line)
    }
}

pub fn roster_faults(entry: &Entry, known: &BTreeMap<String, String>) -> Vec<RosterFault> {
    let table = || list_formats::owned_table(&entry.body, false);
    let Some(owned) = (!entry.flags.is_empty()).then(table).flatten() else {
        return Vec::new();
    };
    let mut read = 0;
    let mut faults = Vec::new();
    for row in &owned.table.rows {
        let Some(first) = row.first() else { continue };
        let line = first.line + entry.body_line.saturating_sub(1);
        let Some(flag) = entry.flags.iter().find(|flag| flag.line == line) else {
            read += 1;
            continue;
        };
        let Some(problem) = flag.words() else {
            continue;
        };
        let label = owned.value(row, Column::Creature);
        let label = splat::content::written::shown(label);
        let target = label.trim();
        let link = Inside::whole(target).unwrap_or(Inside::of(target));
        let named = owned.value(row, Column::Name);
        let name = match (named, link.target) {
            ("", "") => format!("Row on line {line}"),
            ("", target) => known
                .get(target)
                .map_or_else(|| link.shown().to_owned(), Clone::clone),
            (named, _) => named.to_owned(),
        };
        faults.push(RosterFault {
            name,
            line,
            problem,
            before: read,
        });
    }
    faults
}

fn fix_roster(count: usize) -> &'static str {
    if count == 1 {
        "Fix this roster row or remove it in Obsidian before starting the fight."
    } else {
        "Fix these roster rows or remove them in Obsidian before starting the fight."
    }
}

pub(super) fn unread_roster(entry: &Entry, known: &BTreeMap<String, String>) -> Option<String> {
    let faults = roster_faults(entry, known);
    let rows: Vec<_> = faults
        .iter()
        .map(|fault| fault.words().trim_end_matches('.').to_owned())
        .collect();
    (!rows.is_empty()).then(|| {
        format!(
            "{}: {}. {}",
            entry.path,
            rows.join("; "),
            fix_roster(rows.len())
        )
    })
}

pub(super) fn counted_rows(names: &[String]) -> String {
    let mut counted: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match counted.iter_mut().find(|(known, _)| known == name) {
            Some((_, count)) => *count += 1,
            None => counted.push((name, 1)),
        }
    }
    let rows: Vec<String> = counted
        .iter()
        .map(|(name, count)| match count {
            1 => format!("the {name} row"),
            count => format!("the {count} {name} rows"),
        })
        .collect();
    splat_campaign::and_list(&rows)
}

pub(super) fn unreadable(note: Option<&crate::content_workspace::UnreadableNote>) -> bool {
    note.is_some_and(|note| note.copies == 1)
}

impl Row {
    pub(super) fn npc_fault(&self, people: &mut Npcs, snapshot: &Snapshot) -> Option<String> {
        let id = self.npc_id()?;
        people.add(id, &self.name(snapshot), self.number()).err()
    }
}

impl Encounter {
    pub(super) fn fault(&self, snapshot: &Snapshot) -> Option<Fault> {
        let own = self.own_fault(snapshot).err();
        let groups = self.cards().filter(|(group, _)| group.dirty());
        let groups = groups.filter_map(|(group, label)| {
            let mut fault = group.fault(snapshot, Some(self.id))?;
            fault.words = match (&fault.at, group.title()) {
                (_, "") => format!("{} See {label}.", fault.words),
                (At::Empty, _) => format!("Add a creature to {label} first."),
                _ if label != group.title() => format!("{label}: {}", fault.words),
                _ => format!("Group {label}: {}", fault.words),
            };
            if !matches!(fault.at, At::Row(_) | At::Replace(_)) {
                fault.at = At::Group(group.id);
            }
            Some(fault)
        });
        worst(groups.chain(own))
    }

    pub(super) fn own_fault(&self, snapshot: &Snapshot) -> Result<(), Fault> {
        if let Some(fault) = self.unfinished(snapshot, self.more.combat_sync) {
            return Err(fault);
        }
        if let Some(words) = unread_roster(self.entry()?, &snapshot.known_names) {
            return Err(words.into());
        }
        if self.title().is_empty() {
            return Err(Fault::missing("Enter an encounter name.", At::Note));
        }
        let sides = &self.more.sides;
        for (side, data) in sides {
            let foes = data.get("hostile_to").and_then(Value::as_sequence);
            let named = side.as_str().is_some_and(|side| !side.trim().is_empty());
            if !named || foes.is_none_or(|foes| foes.iter().any(|foe| !sides.contains_key(foe))) {
                return Err(format!("The sides of this encounter do not match. {REPAIR}").into());
            }
        }
        let mut keys = BTreeSet::new();
        let mut characters = BTreeSet::new();
        let mut people = Npcs::roster([]);
        for (index, row) in self.rows.iter().enumerate() {
            let at = |words: String| Fault {
                at: At::Row(row.key.clone()),
                ..format!("Row {} ({}){words}", index + 1, row.name(snapshot)).into()
            };
            if row.key.trim().is_empty() || !keys.insert(&row.key) {
                return Err(at(format!(
                    " shares its identity with another row, or has none. {REPAIR}"
                )));
            }
            if !sides.contains_key(row.side.as_str()) {
                return Err(at(": its side is not in this encounter.".into()));
            }
            let reference = match (&row.creature, &row.party_slot) {
                (Some(reference), None) => reference,
                (None, Some(_)) => {
                    return Err("This encounter fills some rows from the campaign’s party. Edit those rows in Library → Made for this campaign. This editor adds party members from the sheets Splat saved last.".to_owned().into());
                }
                _ => return Err(at(" needs one creature or one party member.".into())),
            };
            let Some(entry) = row.entry(&snapshot.catalogue) else {
                return Err(self.gone_creature(snapshot, row, reference));
            };
            let id = entry.id;
            let Some(creature) = snapshot.creature(id) else {
                return Err(at(
                    ": this creature is unavailable in campaign content.".into()
                ));
            };
            if let Some(why) = row.npc_fault(&mut people, snapshot) {
                return Err(at(format!(": {why}")));
            }
            if creature.linked && (!characters.insert(id) || row.number() > 1) {
                return Err(at(" uses the same character more than once. Remove the extra row or reduce its count.".into()));
            }
            let named = |error: String| at(format!(": {error}"));
            let overrides = Overrides::parse(&row.overrides).map_err(named)?;
            let resolved = overrides.resolve_for(entry, &row.side).map_err(named)?;
            if let Some(side) = &overrides.side
                && !sides.contains_key(side.trim())
            {
                return Err(at(format!(
                    ": side {side} is not a side of this encounter."
                )));
            }
            if let Some(initial) = snapshot.starting(row, self.more.combat_sync)
                && let Some(problem) =
                    starting_fault(initial, overrides.max_hp.and(resolved.max_hp))
            {
                return Err(named(problem));
            }
        }
        Ok(())
    }
}

impl<M: Kind> Doc<M> {
    /// All rows with the same trouble at once, so that one visit fixes them.
    fn gone_creature(&self, snapshot: &Snapshot, row: &Row, reference: &EntryRef) -> Fault {
        let catalogue = &snapshot.catalogue;
        let note = catalogue.unreadable_ref(reference);
        let names: Vec<_> = self
            .rows
            .iter()
            .filter(|row| {
                row.missing_creature(catalogue).is_some_and(|other| {
                    catalogue.unreadable_ref(other).is_some() == note.is_some()
                })
            })
            .map(|row| row.name(snapshot))
            .collect();
        let rows = counted_rows(&names);
        let one = names.iter().all(|name| *name == names[0]);
        let words = match (note, catalogue.missing_package_of(reference)) {
            (Some(_), _) if one => {
                format!("Fix the file of {rows} before you save or start a fight.")
            }
            (Some(_), _) => format!("Fix the files of {rows} before you save or start a fight."),
            (None, Some(package)) => format!(
                "Add the package {package} to this campaign, or choose a replacement for {rows}."
            ),
            (None, None) if names.len() == 1 => {
                format!("Choose a replacement for {rows} before you save or start a fight.")
            }
            _ => format!("Choose replacements for {rows} before you save or start a fight."),
        };
        Fault {
            words,
            tone: if unreadable(note) {
                Tone::Error
            } else {
                Tone::Warning
            },
            at: if note.is_some() {
                At::Row(row.key.clone())
            } else {
                At::Replace(row.key.clone())
            },
        }
    }
}

/// A member's trouble: `Wolf (as Dire wolf) · line 12: its file cannot be read.`
pub fn member_fault(shown: &str, base: Option<&str>, line: Option<usize>, cause: &str) -> String {
    let line = line.map_or_else(String::new, |line| format!(" · line\u{a0}{line}"));
    let cause = content::layout::cause_words(cause.trim().trim_end_matches('.'));
    format!("{}{line}: {cause}.", shown_as(shown, base))
}

pub(super) fn shown_as(shown: &str, base: Option<&str>) -> String {
    let shown = shown.trim();
    match base.map(str::trim) {
        Some(base) if !base.is_empty() && base != shown => format!("{shown} (as {base})"),
        _ => shown.to_owned(),
    }
}

/// Why a fight cannot take this member.
pub(super) fn member_problem(
    snapshot: &Snapshot,
    reference: &EntryRef,
    side: &str,
    overrides: Result<&Overrides, &str>,
) -> Result<(), (FaultKind, String)> {
    let catalogue = &snapshot.catalogue;
    let Some(entry) = doc::creature_entry(catalogue, reference) else {
        let note = catalogue.unreadable_ref(reference);
        return Err(if unreadable(note) {
            (FaultKind::Unreadable, "its file cannot be read".into())
        } else if note.is_none() && snapshot.known_names.contains_key(&reference.label()) {
            (FaultKind::NotInPackages, NOT_FOUND.into())
        } else {
            (
                FaultKind::NotInPackages,
                "not in this campaign’s packages".into(),
            )
        });
    };
    let Some(creature) = snapshot.creature(entry.id) else {
        return Err((
            FaultKind::CannotJoin,
            "this creature is unavailable in campaign content".into(),
        ));
    };
    if creature.linked {
        return Err((FaultKind::CannotJoin, LINKED_CAUSE.into()));
    }
    let max = overrides
        .map_err(str::to_owned)
        .and_then(|overrides| overrides.resolve_for(entry, side))
        .map_err(|error| (FaultKind::InvalidChange, error))?
        .max_hp;
    if max.is_none_or(|hp| hp <= 0) {
        return Err((FaultKind::CannotJoin, NO_MAX_HP_CAUSE.into()));
    }
    Ok(())
}

impl Doc<Team> {
    /// `saving`: the encounter that this save also writes.
    pub(super) fn fault(&self, snapshot: &Snapshot, saving: Option<Uuid>) -> Option<Fault> {
        let name = self.title();
        let taken = |known: &NameIndex| self.for_any() && known.taken(name, self.id);
        let gone = self
            .owner()
            .filter(|id| Some(*id) != saving && snapshot.templates.first_with_id(*id).is_none());
        let own = [
            self.unfinished(snapshot, false),
            name.is_empty()
                .then(|| Fault::missing("Enter a group name.", At::Note)),
            taken(&snapshot.group_names)
                .then(|| format!("Another group is named {name}. Choose another name.").into()),
            taken(&snapshot.encounter_names)
                .then(|| format!("An encounter is named {name}. Choose another name.").into()),
            self.more
                .side
                .trim()
                .is_empty()
                .then(|| Fault::missing("Enter a default side for this group.", At::Note)),
            self.rows
                .is_empty()
                .then(|| Fault::missing("Add a creature first.", At::Empty)),
            gone.map(|_| Fault {
                words: "Its encounter was deleted. See Belongs to.".into(),
                tone: Tone::Warning,
                at: At::BelongsTo,
            }),
        ];
        let mut people = Npcs::group();
        let rows = self.rows.iter().filter_map(|row| {
            if let Some(words) = row.npc_fault(&mut people, snapshot) {
                return Some(Fault {
                    words,
                    at: At::Row(row.key.clone()),
                    tone: Tone::Error,
                });
            }
            self.row_fault(row, snapshot)
        });
        worst(own.into_iter().flatten().chain(rows))
    }

    fn row_fault(&self, row: &Row, snapshot: &Snapshot) -> Option<Fault> {
        let overrides = Overrides::parse(&row.overrides);
        let overrides = overrides.as_ref().map_err(String::as_str);
        let side = &self.more.side;
        let (kind, cause) =
            member_problem(snapshot, row.creature.as_ref()?, side, overrides).err()?;
        let base = row.base_name(snapshot);
        Some(Fault {
            words: member_fault(&row.name(snapshot), Some(&base), None, &cause),
            tone: kind.tone(),
            at: At::Row(row.key.clone()),
        })
    }
}

pub(super) fn starting_fault(initial: &Mapping, changed_max: Option<i64>) -> Option<String> {
    for (field, words) in [("hp", "HP"), ("temporary_hp", "Temporary HP")] {
        if initial.get(field).is_some_and(|v| v.as_u64().is_none()) {
            return Some(format!(
                "its starting {words} must be a whole number, 0 or more."
            ));
        }
    }
    let hp = initial.get("hp")?.as_i64()?;
    let max = changed_max?;
    (hp > max).then(|| format!("starting HP {hp} is above the changed maximum of {max}."))
}

impl<M: Kind> Doc<M> {
    /// Words that would be left out of the note, also when checking a recovered draft.
    pub(super) fn unfinished(&self, snapshot: &Snapshot, sync: bool) -> Option<Fault> {
        if self.loot_owned && self.notes_have_loot() {
            return Some("Read-aloud and notes has a Loot heading. Put those lines in the Loot list, or rename the heading.".to_owned().into());
        }
        let (key, field) = self.half_typed(sync.then_some(snapshot))?;
        let row = self.rows.iter().enumerate().find(|(_, row)| row.key == key);
        // Replacement takes the place of the form. Only the count is still within reach.
        let field = if let Some((_, row)) = row
            && let Some(reference) = row.missing_creature(&snapshot.catalogue)
        {
            if self.typed(key, "count").is_none() {
                return Some(self.gone_creature(snapshot, row, reference));
            }
            "count"
        } else {
            field
        };
        let what: Cow<str> = match field {
            line if line.starts_with("loot line ") => {
                "Finish or remove the loot line first.".into()
            }
            "loot" => "Add the loot or clear the field before saving.".into(),
            "quantity" => "Finish or clear the pending loot first.".into(),
            "effect" => "Add or clear the pending effect first.".into(),
            "side" | "changed side" => "Finish or clear the side name first.".into(),
            "count" => "Correct the count before saving.".into(),
            "hp" => "Correct the starting HP before saving.".into(),
            "temporary_hp" => "Correct the temp HP before saving.".into(),
            _ => match STATS.iter().find(|stat| stat.key == field) {
                Some(stat) => format!("Correct the {} change before saving.", stat.label).into(),
                None => "Shorten the display name first.".into(),
            },
        };
        Some(Fault {
            words: row.map_or_else(
                || what.to_string(),
                |(at, row)| format!("Row {} ({}): {what}", at + 1, row.name(snapshot)),
            ),
            tone: if field == "loot" {
                Tone::Info
            } else {
                Tone::Error
            },
            at: row.map_or(At::Note, |_| At::Row(key.to_owned())),
        })
    }
}

/// Names of notes, folded as links are, with the notes that hold each.
#[derive(Default)]
pub(super) struct NameIndex(HashMap<String, Vec<Uuid>>);

impl NameIndex {
    pub fn new<'a>(names: impl Iterator<Item = (Uuid, &'a str)>) -> Self {
        let mut index = Self::default();
        for (id, name) in names {
            index.add(id, name);
        }
        index
    }

    fn add(&mut self, id: Uuid, name: &str) {
        self.0.entry(links::fold(name.trim())).or_default().push(id);
    }

    /// The plan can ask for a free name before the next campaign read.
    pub fn saved(&mut self, id: Uuid, old: Option<&str>, name: Option<&str>) {
        if old == name {
            return;
        }
        if let Some(old) = old
            && let Some(ids) = self.0.get_mut(&links::fold(old.trim()))
            && let Some(at) = ids.iter().position(|&holder| holder == id)
        {
            ids.swap_remove(at);
        }
        if let Some(name) = name {
            self.add(id, name);
        }
    }

    pub fn taken(&self, name: &str, but: Uuid) -> bool {
        let holders = self.0.get(&links::fold(name.trim()));
        holders.is_some_and(|ids| ids.iter().any(|id| *id != but))
    }
}

pub fn matching_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = base.trim();
    let numbered = (2..).map(|number| format!("{base} {number}"));
    std::iter::once(base.to_owned())
        .chain(numbered)
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// The lines of a file that Splat could not read, but not the rows: the table shows them.
pub(super) fn file_notes(path: &str, flags: &[Flag], rows: &[RosterFault]) -> Vec<(String, Tone)> {
    flags
        .iter()
        .filter(|flag| !rows.iter().any(|row| row.line == flag.line))
        .map(|flag| match flag.words() {
            Some(words) => format!("{path}, line {}: {words}", flag.line),
            None => format!("{path}: {}", flag.message),
        })
        .map(|words| (words, Tone::Warning))
        .collect()
}

pub(super) fn unread_member_name(member: &UnreadGroupMember, catalogue: &Catalogue) -> String {
    let entry = member
        .creature
        .clone()
        .and_then(|value| serde_yaml_ng::from_value::<EntryRef>(value).ok())
        .and_then(|reference| catalogue.resolve_ref(&reference).ok())
        .and_then(|id| catalogue.entries.get(&id));
    let base = entry
        .map(|entry| entry.entry.name.clone())
        .or_else(|| doc::link_name(&member.label))
        .unwrap_or_else(|| "Unknown creature".into());
    if member.name.is_empty() {
        base
    } else {
        shown_as(&member.name, Some(&base))
    }
}
