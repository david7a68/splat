//! What the open editors show around their rows.

use super::*;
use crate::design::PendingCount;
use crate::difficulty::Difficulty;
use crate::loot_editor::Roll;
use splat_content_ui::roster::GroupXp;

/// A refreshed line keeps the keyboard in its description. Only the same
/// reward can keep its count, pending actions and Undo.
#[derive(Clone, Copy, PartialEq)]
pub struct LootField {
    pub number: usize,
    pub description: usize,
}

/// The field for a line survives local changes to its description, quantity and position.
/// Only a roll with results belongs in the saved draft. A table choice waits here.
#[derive(Clone, Default)]
pub(super) struct LootFields {
    ids: Vec<LootField>,
    next: usize,
    choice: Option<Roll>,
    removed: Option<LootField>,
    /// While the draft holds rejected words, Escape can restore this list’s last number.
    accepted_quantity: Option<i64>,
}

#[derive(Clone, PartialEq)]
struct LootLine {
    field: LootField,
    line: String,
    typed: Option<String>,
}

impl LootFields {
    /// A table chosen before the read cannot replace a line from the new file.
    /// Pending results return separately, after the draft checks the file.
    pub(super) fn reread(&mut self) {
        self.choice = None;
        self.removed = None;
    }

    fn fresh(&mut self) -> LootField {
        let number = self.next;
        self.next += 1;
        LootField {
            number,
            description: number,
        }
    }

    pub(super) fn replace_lines(&mut self, before: &[String], after: &[String]) {
        if before.len() != after.len() {
            self.ids.clear();
            return;
        }
        for (field, (old, new)) in self.ids.iter_mut().zip(before.iter().zip(after)) {
            if old != new {
                field.number = self.next;
                self.next += 1;
            }
        }
    }

    /// The saved roll records a position in this exact list. If Remove took its
    /// line, keep the field number for Undo, but no valid position for a restart.
    fn follow(&mut self, lines: &[LootLine], roll: Option<&mut Roll>) {
        if let Some((at, _)) = roll.and_then(|roll| roll.replace.as_mut()) {
            let target = self.ids.get(*at).copied().or(self.removed);
            let found = target.and_then(|id| lines.iter().position(|line| line.field == id));
            self.removed = target.filter(|_| found.is_none());
            *at = found.unwrap_or(usize::MAX);
        }
        self.ids = lines.iter().map(|line| line.field).collect();
    }
}

/// The HP or temporary HP that a row starts with, and what the creature has without it.
pub struct Starting {
    pub field: &'static str,
    pub label: &'static str,
    pub usual: Option<i64>,
    pub value: Option<i64>,
}

/// A row as its Changes form reads it.
pub struct Changing {
    pub base: overrides::Base,
    pub values: Result<Overrides, String>,
    /// D&D Beyond sets its HP and conditions.
    pub linked: bool,
    pub wrong: Option<String>,
}

pub struct SyncState {
    pub on: bool,
    pub line: Option<String>,
    pub connect: bool,
}

impl Row {
    pub(super) fn loot(&self) -> Vec<String> {
        Overrides::parse(&self.overrides)
            .ok()
            .and_then(|values| values.loot)
            .map_or_else(Vec::new, |loot| content::loot::parts(&loot))
    }
}

impl Encounters {
    pub fn back_to(&self) -> (&'static str, &'static str) {
        if self.open.from_session.is_some() || self.retrying_fight() {
            ("Session", "Back to session")
        } else {
            ("Encounters", "Back to encounters")
        }
    }

    pub fn retrying_fight(&self) -> bool {
        self.open.retry.is_some()
    }

    pub fn difficulty(&self) -> Option<Difficulty> {
        let (snapshot, draft) = (self.snapshot.as_ref()?, self.open.draft.as_ref()?);
        Some(snapshot.difficulty(&draft.rows, &draft.more.sides, None))
    }

    /// The lines of the table that Splat could not read.
    pub fn unread_rows(&self, table: Table) -> Vec<RosterFault> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        match table {
            Table::Roster => self.open.draft.as_ref().map_or_else(Vec::new, |draft| {
                draft
                    .entry()
                    .map(|entry| roster_faults(entry, &snapshot.known_names))
                    .unwrap_or_default()
            }),
            Table::Group(id) => {
                let members = self.group(id).map(Doc::unread).unwrap_or_default();
                let faults = members.iter().map(|member| RosterFault {
                    name: unread_member_name(member, &snapshot.catalogue),
                    line: member.flag.line,
                    problem: member.flag.words().unwrap_or_default(),
                    before: member.before,
                });
                faults.collect()
            }
        }
    }

    /// What Splat could not read in the open note, with what to do.
    pub fn file_notes(&self) -> Vec<(String, Tone)> {
        let faults = self.unread_rows(Table::Roster);
        let notes = self.open.draft.as_ref().and_then(|draft| {
            let entry = draft.entry().ok()?;
            Some(check::file_notes(&draft.path, &entry.flags, &faults))
        });
        let groups = self.open.draft.iter().flat_map(|draft| &draft.group_faults);
        let groups = groups.map(|words| (words.clone(), Tone::Error));
        groups.chain(notes.unwrap_or_default()).collect()
    }

    /// The encounter that sets this side's rule, even when the group agrees with it.
    pub fn owner_hostility(&self, table: Table, side: &str) -> Option<(String, bool)> {
        let Table::Group(id) = table else { return None };
        let group = self.group(id)?;
        let (owner, sides) = self.group_rules(group.owner());
        Some((owner?, sides.known(side)? == Role::Foe))
    }

    /// The XP of a group and how many of its members can join.
    pub fn members_heading(&self, group: Uuid) -> String {
        self.group(group)
            .map(|group| self.member_cost(group))
            .unwrap_or_default()
    }

    pub(super) fn member_cost(&self, group: &Doc<Team>) -> String {
        let Some(snapshot) = &self.snapshot else {
            return String::new();
        };
        let (_, sides) = self.group_rules(group.owner());
        let (mut faults, mut join, mut xp) = (!group.unread().is_empty(), 0, GroupXp::default());
        for row in &group.rows {
            let values = Overrides::parse(&row.overrides);
            let values = values.as_ref().map_err(String::as_str);
            let reference = row.creature.as_ref();
            let joins = reference.is_some_and(|reference| {
                member_problem(snapshot, reference, &group.more.side, values).is_ok()
            });
            if joins {
                join += row.number();
                let side = row.side_now(&group.more.side);
                let role = sides.joining(side, &group.more.sides);
                xp.add(role, row.entry(&snapshot.catalogue), row.number());
            } else {
                faults = true;
            }
        }
        let xp = xp.label();
        match (faults, join) {
            (true, 0) => "None can join".into(),
            (true, join) => format!("{join} can join · {xp}"),
            _ => xp,
        }
    }

    pub fn changing(&self, key: &str) -> Option<Changing> {
        let row = self.row(key)?;
        let entry = row.entry(&self.snapshot.as_ref()?.catalogue)?;
        let side = row.base_side(self.group_side(self.table_of(key)?));
        let values = Overrides::parse(&row.overrides);
        let resolved = values
            .as_ref()
            .ok()
            .map(|values| values.resolve_for(entry, side));
        Some(Changing {
            base: overrides::Base::of(entry, side),
            linked: entry.fields.contains_key("splat_external"),
            wrong: resolved.and_then(Result::err),
            values,
        })
    }

    /// The encounter has first say, then the groups in the order they will join.
    pub fn sides(&self) -> Sides {
        let mut choices = self
            .open
            .draft
            .as_ref()
            .map(|draft| Sides::from_encounter(&draft.more.sides))
            .unwrap_or_default();
        for group in self.all_groups() {
            let members = group
                .rows
                .iter()
                .filter_map(|row| row.overrides.get("side")?.as_str());
            let declared = group.more.sides.names();
            for name in declared.chain(members).chain([group.more.side.as_str()]) {
                choices.admit(name, &group.more.sides);
            }
        }
        choices
    }

    /// `None` when the row's sheet decides its HP.
    pub fn starting(&self, key: &str) -> Option<[Starting; 2]> {
        let (snapshot, draft) = (self.snapshot.as_ref()?, self.open.draft.as_ref()?);
        let row = draft.row(key)?;
        let entry = row.entry(&snapshot.catalogue)?;
        let saved = snapshot.starting(row, draft.more.combat_sync)?;
        let changes = Overrides::parse(&row.overrides).ok()?;
        let max = if changes.max_hp.is_some() {
            // A fault in another stat says nothing about HP.
            let alone = Overrides {
                max_hp: changes.max_hp,
                ..Overrides::default()
            };
            let now = alone.resolve_for(entry, &row.side);
            now.ok().and_then(|now| now.max_hp)
        } else {
            entry.stat("max_hp").filter(|max| *max > 0)
        };
        // What the row gets without the box.
        let usual =
            |row: &Mapping| StartHp::of(entry, max, changes.max_hp.is_some(), row).now(&self.carry);
        let [hp, _] = usual(&Mapping::new());
        let mut other = saved.clone();
        other.remove("temporary_hp");
        let [_, temporary] = usual(&other);
        let half_typed = self.typed(key, "max_hp").is_some();
        let value = |field: &str| saved.get(field).and_then(Value::as_i64);
        let starting = |field, label, usual| Starting {
            field,
            label,
            usual,
            value: value(field).filter(|value| *value >= 0),
        };
        Some([
            starting("hp", "Starting HP", hp.filter(|_| !half_typed)),
            starting("temporary_hp", "Temp HP", temporary.or(Some(0))),
        ])
    }

    pub fn combat_sync(&self, party: &Party) -> Option<SyncState> {
        let (snapshot, draft) = (self.snapshot.as_ref()?, self.open.draft.as_ref()?);
        self.active.as_ref()?.dndbeyond_campaign_id.as_ref()?;
        let on = draft.more.combat_sync;
        let sheets = draft.rows.iter().filter_map(|row| {
            let creature = snapshot.creature(row.id_in(&snapshot.catalogue)?)?;
            party.sheet(creature.character.as_deref()?)
        });
        let line = if on {
            party.next_fight(&sheets.collect::<Vec<_>>())
        } else {
            Some("Nothing in this encounter reaches D&D Beyond.".into())
        };
        Some(SyncState {
            on,
            line,
            connect: on && !party.connected(),
        })
    }

    /// The loot of the encounter under its draft key, or of a row under its own key.
    pub fn loot(&self, key: &str) -> Vec<String> {
        match &self.open.draft {
            Some(draft) if draft.key.to_string() == key => draft.loot.clone(),
            _ => self.row(key).map_or_else(Vec::new, Row::loot),
        }
    }

    fn loot_fields(&mut self, key: &str) -> Option<&mut LootFields> {
        let lists = if self
            .open
            .draft
            .as_ref()
            .is_some_and(|draft| draft.owns_input(key))
        {
            &mut self.open.draft.as_mut()?.doc.loot_fields
        } else {
            &mut self
                .open
                .all_groups_mut()
                .find(|group| group.owns_input(key))?
                .loot_fields
        };
        Some(lists.entry(key.to_owned()).or_default())
    }

    pub fn loot_lines(&mut self, key: &str) -> Vec<(LootField, String)> {
        let lines = self.loot(key);
        let Some(fields) = self.loot_fields(key) else {
            return Vec::new();
        };
        // First read, or a different list read from the file.
        if fields.ids.len() != lines.len() {
            fields.ids = (0..lines.len()).map(|_| fields.fresh()).collect();
        }
        fields.ids.iter().copied().zip(lines).collect()
    }

    pub fn loot_position(&mut self, key: &str, number: usize) -> Option<usize> {
        self.loot_fields(key)?
            .ids
            .iter()
            .position(|field| field.number == number)
    }

    pub fn loot_quantity(&mut self, key: &str) -> PendingCount {
        let mut count = PendingCount::default();
        if let Some(typed) = self
            .typed(key, "quantity")
            .and_then(crate::loot_editor::quantity)
        {
            if typed.is_err()
                && let Some(n) = self
                    .loot_fields(key)
                    .and_then(|fields| fields.accepted_quantity)
            {
                count = PendingCount::new(n);
            }
            count.review(&typed);
        }
        count
    }

    /// A pending quantity is no history step. The draft keeps the latest input, even when
    /// rejected. The number underneath it stays with the list while the editor is parked.
    pub fn set_loot_quantity(&mut self, key: &str, next: &Result<i64, String>) {
        let previous = next.is_err().then(|| self.loot_quantity(key).field().0);
        let Some(fields) = self.loot_fields(key) else {
            return;
        };
        fields.accepted_quantity = previous;
        let words = match next {
            Ok(1) => None,
            _ => serde_json::to_string(next).ok(),
        };
        self.set_typed(key, "quantity", words);
    }

    pub fn loot_roll(&mut self, key: &str) -> Option<Roll> {
        self.typed(key, ROLL)
            .and_then(|words| serde_json::from_str(words).ok())
            .or_else(|| self.loot_fields(key)?.choice.clone())
    }

    pub fn set_loot_roll(&mut self, key: &str, roll: Option<Roll>) {
        let Some(fields) = self.loot_fields(key) else {
            return;
        };
        let pending = roll.as_ref().filter(|roll| !roll.results.is_empty());
        let pending = pending.and_then(|roll| serde_json::to_string(roll).ok());
        if roll.as_ref().is_none_or(|roll| roll.replace.is_none()) {
            fields.removed = None;
        }
        fields.choice = roll.filter(|_| pending.is_none());
        self.set_typed(key, ROLL, pending);
    }

    /// What the DM types in a line. An act on the loot uses `change_loot`. The loot of the encounter
    /// is no row, so the steps of the rows stay.
    pub fn set_loot(&mut self, key: &str, lines: Vec<String>) -> bool {
        let written = self.write_loot(key, lines);
        if written && self.table_of(key).is_some() {
            self.unrecorded_edit();
        }
        written
    }

    fn write_loot(&mut self, key: &str, lines: Vec<String>) -> bool {
        match &mut self.open.draft {
            Some(draft) if draft.key.to_string() == key => {
                if !draft.loot_owned() {
                    self.fail("Loot contains more than a list. Edit it in Read-aloud and notes.");
                    return false;
                }
                draft.loot = lines;
            }
            _ => {
                if self
                    .row(key)
                    .is_none_or(|row| Overrides::parse(&row.overrides).is_err())
                {
                    return false;
                }
                let joined = content::loot::parts(&lines.join(";")).join("; ");
                self.write_row(key, |row| {
                    row.change(|values| values.loot = (!joined.is_empty()).then_some(joined));
                });
            }
        }
        self.row_changed(
            edit::Owner::Rows(self.loot_table(key)),
            &format!("loot:{key}"),
        );
        true
    }

    fn loot_table(&self, key: &str) -> Table {
        self.table_of(key).unwrap_or(Table::Roster)
    }

    /// An unfinished description moves with its line, including on Undo.
    fn loot_draft(&mut self, key: &str) -> Vec<LootLine> {
        self.loot_lines(key)
            .into_iter()
            .enumerate()
            .map(|(at, (field, line))| LootLine {
                field,
                line,
                typed: self
                    .typed(key, &format!("loot line {at}"))
                    .map(str::to_owned),
            })
            .collect()
    }

    fn put_loot(&mut self, key: &str, draft: &[LootLine]) -> bool {
        let lines = draft.iter().map(|line| line.line.clone()).collect();
        if !self.write_loot(key, lines) {
            return false;
        }
        let mut roll = self.loot_roll(key);
        let fields = self.loot_fields(key).expect("the list just written");
        let old = fields.ids.len();
        fields.follow(draft, roll.as_mut());
        if roll.is_some() {
            self.set_loot_roll(key, roll);
        }
        for at in 0..old.max(draft.len()) {
            let field = format!("loot line {at}");
            self.set_typed(
                key,
                &field,
                draft.get(at).and_then(|line| line.typed.clone()),
            );
        }
        true
    }

    /// Replace one line or append rewards. Undo and Redo exchange just this list.
    pub fn change_loot(
        &mut self,
        key: &str,
        at: Option<usize>,
        rewards: Vec<String>,
        words: String,
        undo: &str,
    ) -> bool {
        let mut before = self.loot_draft(key);
        // Blurring an empty description commits the removal. Undo restores the line
        // before that deletion, including unfinished text on every other line.
        if rewards.is_empty()
            && let Some(line) = at.and_then(|at| before.get_mut(at))
        {
            line.typed.take_if(|words| words.trim().is_empty());
        }
        if at.is_some_and(|at| at >= before.len()) {
            return false;
        }
        let mut lines = before.clone();
        let start = at.unwrap_or(lines.len());
        let end = start + usize::from(at.is_some());
        let owner = edit::Owner::Rows(self.loot_table(key));
        let Some(opening) = self.result_owner(owner) else {
            return false;
        };
        let Some(fields) = self.loot_fields(key) else {
            return false;
        };
        let redo = if rewards.is_empty() {
            design::acts::Redo::NoWords
        } else {
            design::acts::Redo::copy(rewards.join("\n"))
        };
        lines.splice(
            start..end,
            rewards.into_iter().map(|line| LootLine {
                field: fields.fresh(),
                line,
                typed: None,
            }),
        );
        if !self.put_loot(key, &lines) {
            return false;
        }
        let mut after = self.loot_draft(key);
        let key = key.to_owned();
        let object = format!("{opening}:loot:{key}");
        let id = design::ResultOrder::step(design::HasUndo::Now);
        self.open
            .row_acts
            .swap_at(id, object, words, undo, redo, move |world| {
                if world.result_owner(owner) != Some(opening)
                    || world.loot_draft(&key) != after
                    || !world.put_loot(&key, &before)
                {
                    return Err("The loot changed. Splat kept the current list.".into());
                }
                std::mem::swap(&mut before, &mut after);
                world.open.row_acts.show_result(id);
                Ok(())
            });
        self.open.row_acts.owned_by(opening);
        true
    }
}
