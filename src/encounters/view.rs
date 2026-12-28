//! What the open editors show around their rows.

use super::*;
use crate::difficulty::Difficulty;
use splat_content_ui::roster::GroupXp;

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
            _ => self
                .row(key)
                .and_then(|row| Overrides::parse(&row.overrides).ok()?.loot)
                .map_or_else(Vec::new, |loot| content::loot::parts(&loot)),
        }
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
    fn loot_draft(&self, key: &str) -> Vec<(String, Option<String>)> {
        self.loot(key)
            .into_iter()
            .enumerate()
            .map(|(at, line)| {
                let words = self.typed(key, &format!("loot line {at}"));
                (line, words.map(str::to_owned))
            })
            .collect()
    }

    fn put_loot(&mut self, key: &str, draft: Vec<(String, Option<String>)>) -> bool {
        let old = self.loot(key).len();
        let (lines, mut typed): (Vec<_>, Vec<_>) = draft.into_iter().unzip();
        if !self.write_loot(key, lines) {
            return false;
        }
        typed.resize(old.max(typed.len()), None);
        for (at, next) in typed.into_iter().enumerate() {
            let field = format!("loot line {at}");
            self.set_typed(key, &field, next);
        }
        true
    }

    /// Replace one line or append rewards in one step that Undo takes back.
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
            && let Some((_, typed)) = at.and_then(|at| before.get_mut(at))
        {
            typed.take_if(|words| words.trim().is_empty());
        }
        let mut lines = before.clone();
        let start = at.unwrap_or(lines.len());
        let end = start + usize::from(at.is_some());
        if end > lines.len() {
            return false;
        }
        lines.splice(start..end, rewards.into_iter().map(|line| (line, None)));
        if !self.put_loot(key, lines) {
            return false;
        }
        let (after, owner) = (self.loot_draft(key), key.to_owned());
        let (table, object) = (self.loot_table(key), format!("loot:{key}"));
        self.row_done(
            edit::Owner::Rows(table),
            &object,
            words,
            undo.into(),
            move |world| {
                (world.loot_draft(&owner) == after).then_some(())?;
                world.put_loot(&owner, before.clone()).then_some(())
            },
        );
        true
    }
}
