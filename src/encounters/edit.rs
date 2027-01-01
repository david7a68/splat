//! Edits of the open encounter and groups. Every row act leaves one result with Undo, which
//! refuses when the row changed since, or when its table was read again.

use super::doc::counts_up;
use super::*;

/// The place of a row is an object of its own beside the row: a move changes no word of the row.
fn place_of(row: &str) -> String {
    format!("place of {row}")
}

/// The roster of the open encounter, or the members of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    Roster,
    Group(Uuid),
}

/// A creature's result can outlive the editor that added its row.
pub(super) struct AddedRow {
    owner: Uuid,
    table: Table,
    opening: Uuid,
    row: Row,
}

/// The one row that Undo may ignore when looking for uses, then remove after the file write.
pub(super) struct UntouchedRow {
    table: Table,
    opening: Uuid,
    at: usize,
}

impl AddedRow {
    pub(super) fn find(&self, page: &mut Encounters) -> Option<UntouchedRow> {
        let table = self.table;
        let opening = page.result_owner(Owner::Rows(table))?;
        if page.open.id()? != self.owner || opening != self.opening {
            return None;
        }
        let (rows, typed) = page.rows_mut(table)?;
        let at = untouched(rows, typed, &self.row)?;
        Some(UntouchedRow { table, opening, at })
    }
}

impl UntouchedRow {
    pub(super) fn is_at(&self, opening: Uuid, at: usize) -> bool {
        self.opening == opening && self.at == at
    }

    pub(super) fn remove(self, page: &mut Encounters) {
        let (rows, _) = page.rows_mut(self.table).expect("the checked table");
        let row = rows.remove(self.at);
        page.row_gone(self.table, &row.key);
        page.close_lost_row();
    }
}

pub(super) fn untouched(rows: &[Row], typed: &Typed, made: &Row) -> Option<usize> {
    rows.iter()
        .position(|row| row == made)
        .filter(|_| !half_typed(typed, &made.key))
}

/// The rows offered together in one opening of the replacement picker.
#[derive(PartialEq)]
pub struct Replacement {
    table: Table,
    owner: Uuid,
    source: usize,
    missing: EntryRef,
    rows: Vec<ReplacementRow>,
}

#[derive(PartialEq)]
struct ReplacementRow {
    at: usize,
    key: String,
    name: String,
}

impl Replacement {
    pub fn all_rows(&self) -> Option<String> {
        (self.rows.len() > 1).then(|| {
            let names: Vec<_> = self.rows.iter().map(|row| row.name.clone()).collect();
            check::counted_rows(&names)
        })
    }
}

/// Rows belong to one opening. The list of groups belongs to the encounter across reloads.
#[derive(Clone, Copy)]
pub(super) enum Owner {
    Rows(Table),
    Groups,
}

/// Where the finder adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roster {
    Encounter,
    Group,
}

#[derive(Clone, Debug)]
pub enum RowMove {
    Up,
    Down,
    Onto(String),
}

const CHANGED: &str = "This changed since. Nothing was undone.";

/// The count edit that stopped keyboard Undo. A missing creature keeps its
/// starting limit while valid digits update the draft one at a time.
pub(super) struct CountEdit {
    owner: Uuid,
    key: String,
    missing_limit: Option<(EntryRef, u64)>,
}

/// What the DM typed that is not a value yet, by `row:field`.
pub(super) type Typed = BTreeMap<String, String>;

/// Whether this row holds words that are not a value yet.
pub(super) fn half_typed(typed: &Typed, key: &str) -> bool {
    let mut rows = typed.keys().filter_map(|name| name.rsplit_once(':'));
    rows.any(|(row, _)| row == key)
}

/// The neighbours of a row, to put it back beside them.
struct Place(usize, Option<String>, Option<String>);

impl Place {
    fn of(rows: &[Row], at: usize) -> Self {
        let key = |at: usize| rows.get(at).map(|row| row.key.clone());
        Self(at, at.checked_sub(1).and_then(key), key(at + 1))
    }

    fn restore(&self, rows: &mut Vec<Row>, row: Row) {
        let find =
            |key: &Option<String>| rows.iter().position(|row| Some(&row.key) == key.as_ref());
        let at = find(&self.2)
            .or_else(|| find(&self.1).map(|at| at + 1))
            .unwrap_or(self.0.min(rows.len()));
        rows.insert(at, row);
    }
}

pub(super) fn index(rows: &[Row], key: &str) -> Option<usize> {
    rows.iter().position(|row| row.key == key)
}

impl Row {
    pub(super) fn uses_creature(&self, id: Uuid) -> bool {
        self.creature
            .as_ref()
            .is_some_and(|reference| reference.id == Some(id))
    }

    /// Group members inherit their side. Once copied, a member keeps its override.
    pub fn edits_base_side(&self) -> bool {
        !self.side.is_empty() && !self.overrides.contains_key("side")
    }
}

impl Creature {
    pub(super) fn new_row(&self, table: Table) -> Row {
        let mut row = new_row(table, self.stat.unwrap_or(self.id), self.party);
        if self.stat.is_some() {
            row.set_npc(self.id, &self.name);
        }
        row
    }
}

fn new_row(table: Table, id: Uuid, party: bool) -> Row {
    match table {
        Table::Roster => Row::slot(id, if party { "party" } else { "enemies" }),
        Table::Group(_) => Row::member(id),
    }
}

impl Encounters {
    pub fn all_groups(&self) -> impl Iterator<Item = &Doc<Team>> {
        self.open.groups()
    }

    pub fn group(&self, id: Uuid) -> Option<&Doc<Team>> {
        self.all_groups().find(|group| group.id == id)
    }

    pub fn group_mut(&mut self, id: Uuid) -> Option<&mut Doc<Team>> {
        self.open.all_groups_mut().find(|group| group.id == id)
    }

    pub fn rows(&self, table: Table) -> &[Row] {
        match table {
            Table::Roster => self.open.draft.as_ref().map_or(&[], |draft| &draft.rows),
            Table::Group(id) => self.group(id).map_or(&[], |group| &group.rows),
        }
    }

    fn rows_mut(&mut self, table: Table) -> Option<(&mut Vec<Row>, &mut Typed)> {
        Some(match table {
            Table::Roster => self.open.draft.as_mut()?.doc.table(),
            Table::Group(id) => self.group_mut(id)?.table(),
        })
    }

    pub fn table_of(&self, key: &str) -> Option<Table> {
        let holds = |rows: &[Row]| index(rows, key).is_some();
        let group = self.all_groups().find(|group| holds(&group.rows));
        group
            .map(|group| Table::Group(group.id))
            .or_else(|| holds(self.rows(Table::Roster)).then_some(Table::Roster))
    }

    pub fn row(&self, key: &str) -> Option<&Row> {
        self.rows(self.table_of(key)?)
            .iter()
            .find(|row| row.key == key)
    }

    /// The side the group gives its members; nothing for a roster row.
    pub fn group_side(&self, table: Table) -> &str {
        match table {
            Table::Roster => "",
            Table::Group(id) => self.group(id).map_or("", |group| &group.more.side),
        }
    }

    pub(super) fn result_owner(&self, owner: Owner) -> Option<Uuid> {
        Some(match owner {
            Owner::Rows(Table::Roster) => self.open.draft.as_ref()?.key,
            Owner::Rows(Table::Group(id)) => self.group(id)?.key,
            Owner::Groups => self.open.draft.as_ref()?.id,
        })
    }

    /// Whether an act of this owner is on an open table. A later act on the same row can hide its
    /// result, and Ctrl+Z still takes it back here.
    pub fn owns_row_act(&self, owner: &str) -> bool {
        let groups = self.all_groups().map(|group| group.key);
        let draft = self.open.draft.iter();
        let mut open = groups.chain(draft.flat_map(|draft| [draft.key, draft.id]));
        open.any(|key| owner == key.to_string())
    }

    pub fn row_results(&self) -> impl Iterator<Item = &design::acts::Act<Self>> {
        self.open.row_acts.shown(|owner| self.owns_row_act(owner))
    }

    /// A one-way Undo in the open editor. A later act on the object takes the
    /// place of the result on screen, and Ctrl+Z still goes back through both. So `undo` compares
    /// the object with what this act left, and answers `None` when it changed since.
    pub(super) fn row_done(
        &mut self,
        owner: Owner,
        object: &str,
        words: String,
        label: String,
        undo: impl Fn(&mut Self) -> Option<()> + 'static,
    ) {
        let Some(key) = self.result_owner(owner) else {
            return;
        };
        let undo = move |world: &mut Self| {
            let mine = world.result_owner(owner) == Some(key);
            let done = mine.then(|| undo(world)).flatten();
            done.ok_or_else(|| CHANGED.into())
        };
        let object = format!("{key}:{object}");
        self.open.row_acts.checked(object, words, label, undo);
        self.open.row_acts.owned_by(key);
    }

    /// The object changed by other means: its result ends.
    pub(super) fn row_changed(&mut self, owner: Owner, object: &str) {
        if let Some(key) = self.result_owner(owner) {
            self.open.row_acts.changed(format!("{key}:{object}"));
        }
    }

    /// The row is gone with the act that made it: no step of it can work.
    fn row_gone(&mut self, table: Table, row: &str) {
        if let Some(key) = self.result_owner(Owner::Rows(table)) {
            for object in [row.to_owned(), place_of(row), format!("loot:{row}")] {
                self.open.row_acts.end(format!("{key}:{object}"));
            }
        }
    }

    /// An edit that no act records. The keys do not go back past it.
    pub(super) fn unrecorded_edit(&mut self) {
        self.open.count_edit = None;
        self.open.row_acts.end_steps();
        self.acts.end_steps();
    }

    pub(super) fn edit_row(&mut self, key: &str, edit: impl FnOnce(&mut Row)) {
        if self.write_row(key, edit) {
            self.unrecorded_edit();
        }
    }

    /// The change of an act that leaves its own step, so the older steps stay for the keys.
    pub(super) fn write_row(&mut self, key: &str, edit: impl FnOnce(&mut Row)) -> bool {
        let Some(table) = self.table_of(key) else {
            return false;
        };
        let Some((rows, _)) = self.rows_mut(table) else {
            return false;
        };
        let Some(row) = rows.iter_mut().find(|row| row.key == key) else {
            return false;
        };
        let before = row.clone();
        edit(row);
        if *row == before {
            return false;
        }
        for object in [key, &place_of(key)] {
            self.row_changed(Owner::Rows(table), object);
        }
        self.include_sides(&self.sides());
        true
    }

    /// Give each side of the encounter's rows its entry. The answer is what `from` added.
    fn include_sides(&mut self, from: &Sides) -> Mapping {
        let Some(draft) = &mut self.open.draft else {
            return Mapping::new();
        };
        let known = draft.more.sides.clone();
        draft.doc.include_sides(from);
        let sides = draft.more.sides.iter();
        let new = sides.filter(|(side, _)| !known.contains_key(side));
        new.map(|(side, data)| (side.clone(), data.clone()))
            .collect()
    }

    pub(super) fn all_typed(&self) -> impl Iterator<Item = &Typed> {
        let groups = self.all_groups().map(|group| &group.typed);
        let own = self.open.draft.iter().map(|draft| &draft.typed);
        own.chain(groups)
    }

    pub fn row_unfinished(&self, key: &str) -> bool {
        self.all_typed().any(|typed| half_typed(typed, key))
    }

    /// The unfinished text of a row, or of a whole draft under its `key`.
    pub fn typed(&self, key: &str, field: &str) -> Option<&str> {
        let name = format!("{key}:{field}");
        let mut all = self.all_typed();
        all.find_map(|typed| typed.get(&name)).map(String::as_str)
    }

    pub fn type_in(&mut self, key: &str, field: &str, words: Option<String>) {
        if self.set_typed(key, field, words) {
            self.unrecorded_edit();
        }
    }

    /// Store input as part of an action. Clearing submitted fields keeps the action's Undo.
    pub fn set_typed(&mut self, key: &str, field: &str, words: Option<String>) -> bool {
        let typed = match &mut self.open.draft {
            Some(draft) if draft.owns_input(key) => &mut draft.doc.typed,
            _ => match self.open.all_groups_mut().find(|g| g.owns_input(key)) {
                Some(group) => &mut group.typed,
                None => return false,
            },
        };
        let name = format!("{key}:{field}");
        if typed.get(&name) == words.as_ref() {
            return false;
        }
        match words {
            Some(words) => typed.insert(name, words),
            None => typed.remove(&name),
        };
        if let Some(Table::Group(id)) = self.table_of(key) {
            self.settle_group(id);
        }
        true
    }

    /// Ordinary group members can repeat even when missing. A person with a
    /// hand-edited count can only move down towards one.
    pub(super) fn count_limit(&self, snapshot: &Snapshot, table: Table, row: &Row) -> u64 {
        if row.can_repeat(snapshot)
            || matches!(table, Table::Group(_)) && row.roster_identity(snapshot).is_none()
        {
            return content::encounter_group::MAX_COUNT;
        }
        if table == Table::Roster
            && let Some(edit) = &self.open.count_edit
            && edit.key == row.key
            && self.result_owner(Owner::Rows(table)) == Some(edit.owner)
            && let Some((missing, limit)) = &edit.missing_limit
            && row.npc_id().is_none()
            && row.missing_creature(&snapshot.catalogue) == Some(missing)
        {
            return row.number().max(*limit);
        }
        row.number()
    }

    pub fn set_count(&mut self, key: &str, count: &Result<i64, String>) {
        let Some(table) = self.table_of(key) else {
            return;
        };
        let Some((row, snapshot)) = self.row(key).zip(self.snapshot.as_ref()) else {
            return;
        };
        let limit = self.count_limit(snapshot, table, row);
        let missing_limit = row
            .missing_creature(&snapshot.catalogue)
            .map(|missing| (missing.clone(), limit));
        let mut changed = false;
        if let Ok(count) = count {
            let count = RowCount::new(u64::try_from(*count).unwrap_or(1));
            if count.get() > limit {
                return;
            }
            changed = self.write_row(key, |row| row.count = count);
        }
        if self.set_typed(key, "count", count.clone().err()) || changed {
            self.unrecorded_edit();
            self.open.count_edit = self
                .result_owner(Owner::Rows(table))
                .map(|owner| CountEdit {
                    owner,
                    key: key.to_owned(),
                    missing_limit,
                });
        }
    }

    pub fn count_stops_undo(&self) -> bool {
        self.open.count_edit.as_ref().is_some_and(|edit| {
            self.table_of(&edit.key)
                .and_then(|table| self.result_owner(Owner::Rows(table)))
                == Some(edit.owner)
        })
    }

    /// Both menu choices and typed labels bring their relation along with the key.
    fn choose_side(&mut self, table: Table, words: &str) -> String {
        let choices = self.sides();
        let side = sides::key(choices.names(), words.trim());
        if let Table::Group(id) = table
            && choices.role(side) == Role::Neutral
            && let Some(group) = self.group_mut(id)
        {
            group.more.sides.admit(side, &choices);
        }
        side.to_owned()
    }

    pub fn set_side(&mut self, key: &str, side: &str) {
        let Some(table) = self.table_of(key) else {
            return;
        };
        if side.trim().is_empty() {
            return;
        }
        let side = self.choose_side(table, side);
        if self.row(key).is_some_and(Row::edits_base_side) {
            self.edit_row(key, |row| row.side = side);
        } else {
            self.change(key, |values| values.side = Some(side));
        }
    }

    pub fn set_initiative_group(&mut self, key: &str, group: &str) {
        self.edit_row(key, |row| {
            if group.trim().is_empty() {
                row.extra.remove("initiative_group");
            } else {
                row.extra.insert("initiative_group".into(), group.into());
            }
        });
    }

    /// The HP a row starts with; `None` for what the creature has.
    pub fn set_starting(
        &mut self,
        key: &str,
        field: &'static str,
        value: Option<&Result<i64, String>>,
    ) {
        match value {
            Some(Ok(value)) => self.edit_row(key, |row| {
                row.initial.insert(field.into(), (*value).max(0).into());
            }),
            None => self.edit_row(key, |row| {
                row.initial.remove(field);
            }),
            Some(Err(_)) => {}
        }
        let typed = value.and_then(|value| value.clone().err());
        self.type_in(key, field, typed);
    }

    fn row_title(&self, key: &str) -> String {
        let row = self.row(key).zip(self.snapshot.as_ref());
        row.map_or_else(String::new, |(row, snapshot)| {
            crate::library::presentation::list_subtitle(&row.name(snapshot), row.file(snapshot))
        })
    }

    /// Edit the rows of a table and leave one result. Undo puts back each row that changed; it
    /// refuses when one of them is not as this edit left it.
    fn row_act(
        &mut self,
        table: Table,
        changed: &str,
        (words, label): (String, String),
        from: &Sides,
        edit: impl FnOnce(&mut Vec<Row>),
    ) {
        let Some((rows, typed)) = self.rows_mut(table) else {
            return;
        };
        let before = rows.clone();
        edit(rows);
        let kept = |row: &Row| row.key != changed && before.contains(row) && rows.contains(row);
        let made: Vec<_> = rows.iter().filter(|row| !kept(row)).cloned().collect();
        let was = before.iter().enumerate().filter(|(_, row)| !kept(row));
        let was: Vec<_> = was
            .map(|(at, row)| (Place::of(&before, at), Arc::new(row.clone())))
            .collect();
        // Half-typed words go and come back with their row.
        let gone = |key: &str| index(&before, key).is_some() && index(rows, key).is_none();
        let half: Typed = typed
            .extract_if(.., |name, _| {
                name.rsplit_once(':').is_some_and(|(key, _)| gone(key))
            })
            .collect();
        // A person may already have two slots in the file. Only a fresh slot
        // for that person blocks Undo of the removal.
        let lost = was
            .iter()
            .find(|(_, row)| row.key == changed && gone(changed));
        if let Some((_, row)) = lost {
            self.removed_rows.retain(|row| row.strong_count() > 0);
            self.removed_rows.push(Arc::downgrade(row));
        }
        let removed = lost
            .and_then(|(_, row)| row.roster_identity(self.snapshot.as_ref()?))
            .map(|id| {
                let existing: Vec<_> = self
                    .person_rows(table, id)
                    .map(|row| row.key.clone())
                    .collect();
                (id, existing)
            });
        let brought = self.include_sides(from);
        self.close_lost_row();
        self.row_changed(Owner::Rows(table), &place_of(changed));
        self.row_done(Owner::Rows(table), changed, words, label, move |world| {
            if let Some((id, existing)) = &removed
                && world
                    .person_rows(table, *id)
                    .any(|row| !existing.contains(&row.key))
            {
                return None;
            }
            let (rows, typed) = world.rows_mut(table)?;
            let mine = |row: &Row| was.iter().any(|(_, old)| old.key == row.key);
            let as_made = |row: &Row| {
                if mine(row) {
                    // A change in place leaves unfinished fields on the row.
                    rows.contains(row)
                } else {
                    untouched(rows, typed, row).is_some()
                }
            };
            made.iter().all(as_made).then_some(())?;
            // A count or a replacement changes a row in place. Only a removed row
            // needs its neighbours to find its old place.
            rows.retain(|row| {
                !made.contains(row)
                    || was
                        .iter()
                        .any(|(_, old)| old.key == row.key && old.as_ref() != row)
            });
            for (place, row) in &was {
                if let Some(at) = index(rows, &row.key) {
                    rows[at] = row.as_ref().clone();
                } else {
                    place.restore(rows, row.as_ref().clone());
                }
            }
            typed.extend(half.clone());
            let gone = made.iter().filter(|row| index(rows, &row.key).is_none());
            for key in Vec::from_iter(gone.map(|row| &row.key)) {
                world.row_gone(table, key);
            }
            if let Some(draft) = &mut world.open.draft {
                draft.doc.drop_sides(&brought);
            }
            world.include_sides(&Sides::default());
            world.close_lost_row();
            Some(())
        });
    }

    fn person_rows(&self, table: Table, id: Uuid) -> impl Iterator<Item = &Row> {
        self.snapshot
            .iter()
            .flat_map(move |snapshot| snapshot.person_rows(self.rows(table), id))
    }

    fn close_lost_row(&mut self) {
        let open = self.open.expanded.take();
        self.open.expanded = open.filter(|key| self.row(key).is_some());
    }

    fn append(&mut self, table: Table, rows: Vec<Row>, from: &Sides, said: (String, String)) {
        if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
            let first = first.key.clone();
            self.row_added = Some(last.key.clone());
            self.row_act(table, &first, said, from, |list| list.extend(rows));
        }
    }

    pub fn remove_row(&mut self, key: &str) {
        let Some(table) = self.table_of(key) else {
            return;
        };
        let rows = self.rows(table);
        let at = index(rows, key).expect("the row in its table");
        let next = self
            .move_target(table, at, &RowMove::Down)
            .or_else(|| self.move_target(table, at, &RowMove::Up))
            .or_else(|| {
                let party = row_count::is_party(rows[at].side_now(""));
                if party {
                    rows.iter().position(|r| r.key != key)
                } else {
                    rows.iter().rposition(|r| r.key != key)
                }
            });
        self.row_focus = next.map(|at| rows[at].key.clone());
        let name = self.row_title(key);
        let said = (format!("Removed “{name}”."), format!("Undo remove {name}"));
        self.row_act(table, key, said, &Sides::default(), |rows| {
            rows.retain(|row| row.key != key);
        });
    }

    pub fn copy_row_blocked(&self, key: &str) -> Option<&'static str> {
        self.typed(key, "count").map(|_| "Correct the count first.")
    }

    /// A name match offers a choice in the row menu. Only the DM can make the link.
    pub fn world_links(&self, table: Table, key: &str) -> Vec<(Uuid, String, Option<String>)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let Some(row) = self.rows(table).iter().find(|row| row.key == key) else {
            return Vec::new();
        };
        snapshot
            .possible_people(row)
            .iter()
            .map(|person| {
                let blocked = self
                    .copy_row_blocked(key)
                    .map(str::to_owned)
                    .or_else(|| {
                        (row.number() != 1)
                            .then(|| "Use Change one to link one creature.".to_owned())
                    })
                    .or_else(|| self.cannot_add(table, person));
                (person.id, person.choice_name(), blocked)
            })
            .collect()
    }

    pub fn link_person(&mut self, table: Table, key: &str, id: Uuid) {
        let choices = self.world_links(table, key);
        let Some((_, name, blocked)) = choices.into_iter().find(|choice| choice.0 == id) else {
            self.acts
                .refuse("The row or World note changed. Choose again.");
            return;
        };
        if let Some(why) = blocked {
            self.acts.refuse(why);
            return;
        }
        let said = (
            format!("Linked this row to “{name}”."),
            format!("Undo link to {name}"),
        );
        self.row_act(table, key, said, &Sides::default(), |rows| {
            let at = index(rows, key).expect("the row with this choice");
            rows[at].set_npc_id(id);
        });
    }

    pub fn duplicate_row(&mut self, key: &str) {
        if let Some(key) = self.copy_row(key, false) {
            self.row_focus = Some(key);
        }
    }

    pub fn change_one(&mut self, key: &str) -> Option<String> {
        self.copy_row(key, true)
    }

    fn copy_row(&mut self, key: &str, split: bool) -> Option<String> {
        let table = self.table_of(key)?;
        let at = index(self.rows(table), key)?;
        let row = &self.rows(table)[at];
        let snapshot = self.snapshot.as_ref()?;
        if !row.can_repeat(snapshot)
            || self.copy_row_blocked(key).is_some()
            || split && row.count.is_one()
        {
            return None;
        }
        let mut copy = row.copy();
        let name = self.row_title(key);
        let count = copy.number();
        let made = copy.key.clone();
        let said = if split {
            // The split belongs to the new row. The source keeps its own result.
            copy.count = RowCount::ONE;
            (
                format!("Separated one “{name}” from {count}."),
                format!("Undo split {name}"),
            )
        } else {
            let what = if count > 1 {
                format!("{count} × {name}")
            } else {
                format!("“{name}”")
            };
            (format!("Added {what}."), format!("Undo add {name}"))
        };
        self.row_act(table, &made, said, &Sides::default(), |rows| {
            if split {
                rows[at].count = RowCount::new(count - 1);
            }
            rows.insert(at + 1, copy);
        });
        Some(made)
    }

    /// Only the roster has a separate Party block. A group has one list of members.
    pub fn move_target(&self, table: Table, from: usize, to: &RowMove) -> Option<usize> {
        let rows = self.rows(table);
        let party = |row: &Row| table == Table::Roster && row_count::is_party(row.side_now(""));
        let source = party(rows.get(from)?);
        let same = |at: &usize| source == party(&rows[*at]);
        match to {
            RowMove::Up => (0..from).rev().find(same),
            RowMove::Down => (from + 1..rows.len()).find(same),
            RowMove::Onto(target) => index(rows, target).filter(|at| *at != from && same(at)),
        }
    }

    pub fn move_row(&mut self, key: &str, to: &RowMove) {
        let Some(table) = self.table_of(key) else {
            return;
        };
        let Some(from) = index(self.rows(table), key) else {
            return;
        };
        let Some(to) = self.move_target(table, from, to) else {
            return;
        };
        self.row_focus = Some(key.to_owned());
        let name = self.row_title(key);
        let (words, label) = (format!("Moved “{name}”."), format!("Undo move {name}"));
        let Some((rows, _)) = self.rows_mut(table) else {
            return;
        };
        let place = Place::of(rows, from);
        let row = rows.remove(from);
        rows.insert(to, row);
        self.include_sides(&Sides::default());
        // The row stays as it is, so the result of its last change keeps its Undo, and the Undo of
        // the move keeps what the row has then.
        let (object, moved) = (place_of(key), key.to_owned());
        self.row_done(Owner::Rows(table), &object, words, label, move |world| {
            let (rows, _) = world.rows_mut(table)?;
            let row = rows.remove(index(rows, &moved)?);
            place.restore(rows, row);
            Some(())
        });
    }

    pub fn replacement_for(&self, table: Table, key: &str) -> Option<Replacement> {
        let snapshot = self.snapshot.as_ref()?;
        let catalogue = &snapshot.catalogue;
        let rows = self.rows(table);
        let missing = rows[index(rows, key)?].missing_creature(catalogue)?;
        if catalogue.unreadable_ref(missing).is_some() {
            return None;
        }
        let rows: Vec<_> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.missing_creature(catalogue) == Some(missing))
            .map(|(at, row)| ReplacementRow {
                at,
                key: row.key.clone(),
                name: row.name(snapshot),
            })
            .collect();
        Some(Replacement {
            table,
            owner: self.result_owner(Owner::Rows(table))?,
            source: rows.iter().position(|row| row.key == key)?,
            missing: missing.clone(),
            rows,
        })
    }

    /// Replace only the rows the DM saw, while they still need the same repair.
    pub fn replace_creature(&mut self, offer: &Replacement, creature: Uuid, all: bool) -> bool {
        let table = offer.table;
        let source = &offer.rows[offer.source];
        let chosen = self.snapshot.as_ref().and_then(|s| s.creature(creature));
        let Some(chosen) = chosen.filter(|c| c.can_repeat()) else {
            self.acts
                .refuse("That creature is no longer available. Choose another.");
            return false;
        };
        if self.replacement_for(table, &source.key).as_ref() != Some(offer) {
            self.acts
                .refuse("The rows changed. Check them before choosing a replacement.");
            return false;
        }
        let to = EntryRef::id(chosen.id);
        let name = &source.name;
        let targets = if all {
            &offer.rows[..]
        } else {
            std::slice::from_ref(source)
        };
        let target = offer
            .all_rows()
            .filter(|_| all)
            .unwrap_or_else(|| format!("“{name}”"));
        let words = format!("Replaced {target} with {}.", chosen.choice_name());
        let undo = if targets.iter().any(|row| row.name != *name) {
            format!("Undo replace {target}")
        } else {
            format!("Undo replace {name}")
        };
        let undo = if chosen.file.is_some() {
            format!("{undo} with {}", chosen.choice_name())
        } else {
            undo
        };
        self.open.expanded = None;
        self.row_act(
            table,
            &source.key,
            (words, undo),
            &Sides::default(),
            |rows| {
                for target in targets {
                    let row = &mut rows[target.at];
                    if table == Table::Roster {
                        row.overrides
                            .insert("name".into(), target.name.clone().into());
                    }
                    row.creature = Some(to.clone());
                }
            },
        );
        true
    }

    // Adding.

    pub(super) fn add_table(&self, roster: Roster) -> Option<Table> {
        match roster {
            Roster::Encounter => {
                let target = self.open.draft.as_ref()?.target();
                Some(target.map_or(Table::Roster, |group| Table::Group(group.id)))
            }
            Roster::Group => Some(Table::Group(self.open.group.as_ref()?.id)),
        }
    }

    /// Where a creature goes that another page or the form makes.
    pub(super) fn adding(&self) -> Option<Table> {
        let group = self.open.group.is_some();
        self.add_table([Roster::Encounter, Roster::Group][usize::from(group)])
    }

    pub(super) fn cannot_add(&self, table: Table, creature: &Creature) -> Option<String> {
        if creature.linked && table != Table::Roster {
            return Some("A group cannot include a party member or a linked sheet.".into());
        }
        creature.unavailable.clone().or_else(|| {
            self.person_rows(table, creature.id)
                .next()
                .map(|_| match table {
                    Table::Roster => "Already in the roster.".into(),
                    Table::Group(_) => "Already in the group.".into(),
                })
        })
    }

    pub fn add_creature(&mut self, roster: Roster, id: Uuid, separate: bool) -> Option<String> {
        self.add_creatures(roster, id, 1, separate)
    }

    pub fn add_creatures(
        &mut self,
        roster: Roster,
        id: Uuid,
        count: u64,
        separate: bool,
    ) -> Option<String> {
        let table = self.add_table(roster)?;
        let why = self.add_to_table(table, id, count, separate).err();
        if why.is_none() {
            self.ask_search();
        }
        why
    }

    /// A drop or a reader adds to the same table as the finder and keeps the current focus.
    pub fn add_from_reader(&mut self, id: Uuid, count: u64) -> Result<design::ResultOrder, String> {
        let table = self.adding().ok_or(STILL_READING)?;
        self.add_to_table(table, id, count, false)?;
        Ok(self
            .open
            .row_acts
            .newest_first()
            .next()
            .expect("this add")
            .id)
    }

    fn add_to_table(
        &mut self,
        table: Table,
        id: Uuid,
        count: u64,
        separate: bool,
    ) -> Result<(), String> {
        let creature = self
            .snapshot
            .as_ref()
            .and_then(|all| all.creature(id))
            .ok_or(STILL_READING)?;
        if let Some(why) = self.cannot_add(table, creature) {
            return Err(why);
        }
        let (name, party) = (creature.choice_name(), creature.party);
        let more = creature.can_repeat() && !separate;
        let mut row = creature.new_row(table);
        if creature.can_repeat() {
            row.count = RowCount::new(count);
        }
        self.put(table, row, &name, more);
        if !party {
            self.recent.retain(|other| *other != id);
            self.recent.insert(0, id);
            self.recent.truncate(12);
        }
        Ok(())
    }

    /// Add a creature that the last read of the campaign may not hold yet.
    pub(super) fn add_new(
        &mut self,
        table: Table,
        id: Uuid,
        name: &str,
        count: u64,
    ) -> Option<AddedRow> {
        let read = self.snapshot.as_ref().and_then(|all| all.creature(id));
        let party = read.is_some_and(|creature| creature.party);
        let mut row = new_row(table, id, party);
        row.count = RowCount::new(count);
        let key = row.key.clone();
        let choice = read.map(|creature| creature.choice_name());
        self.put(table, row, choice.as_deref().unwrap_or(name), true);
        // A count on an existing row never gives the caller ownership of that row.
        let row = self.rows(table).last().filter(|row| row.key == key)?;
        Some(AddedRow {
            owner: self.open.id()?,
            table,
            opening: self.result_owner(Owner::Rows(table))?,
            row: row.clone(),
        })
    }

    /// Add `new`, or with `more` count up the last row when it is the same creature.
    fn put(&mut self, table: Table, new: Row, name: &str, more: bool) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let place = match table {
            Table::Roster => String::new(),
            Table::Group(id) => self
                .editor_group_label(id)
                .map_or_else(String::new, |name| format!(" to {name}")),
        };
        let copy = self.open.copying_row();
        let waits = |key: &str| copy == Some(key) || self.row_unfinished(key);
        let last = more.then(|| counts_up(self.rows(table), &new, &snapshot.catalogue, waits));
        let last = last.flatten();
        let label = format!("Undo add {name}");
        let many = times(new.number());
        let mut words = format!("Added {many}“{name}”{place}.");
        let Some(last) = last else {
            self.append(table, vec![new], &Sides::default(), (words, label));
            return;
        };
        let (key, count) = (last.key.clone(), last.number() + new.number());
        self.row_added = Some(key.clone());
        words += &format!(" Count is now {count}.");
        self.row_act(table, &key, (words, label), &Sides::default(), |rows| {
            let last = rows.last_mut().expect("the row that takes one more");
            last.count = RowCount::new(count);
        });
    }

    pub fn add_party(&mut self) {
        let missing = self.party_choices("").into_iter();
        let rows: Vec<_> = missing
            .filter(|member| !member.in_roster)
            .map(|member| Row::slot(member.id, "party"))
            .collect();
        let said = ("Added the party.".into(), "Undo add party".into());
        self.append(Table::Roster, rows, &Sides::default(), said);
        self.ask_search();
    }

    pub fn set_party_member(&mut self, id: Uuid, include: bool) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let key = self
            .person_rows(Table::Roster, id)
            .next()
            .map(|row| row.key.clone());
        match (include, key) {
            (false, Some(key)) => self.remove_row(&key),
            (true, None) => {
                let name = snapshot.creature(id).map(|c| c.choice_name());
                let Some(name) = name else { return };
                let said = (format!("Added “{name}”."), format!("Undo add {name}"));
                let rows = vec![Row::slot(id, "party")];
                self.append(Table::Roster, rows, &Sides::default(), said);
            }
            _ => {}
        }
    }

    pub fn saved_group_blocked(&self, group: &RunGroup) -> Option<String> {
        group.problem.clone().or_else(|| {
            let here = self.rows(Table::Roster).iter().filter_map(Row::npc_id);
            Npcs::roster(here).add_group(group).err()
        })
    }

    pub fn add_saved_group(&mut self, group: &RunGroup) {
        if self.saved_group_blocked(group).is_some() || self.open.draft.is_none() {
            return;
        }
        let name = self.group_label(group);
        let said = (
            format!("Added “{name}” to the roster."),
            format!("Undo add {name} to the roster"),
        );
        self.append(Table::Roster, group_rows(group), &group.sides, said);
    }

    // The groups of the open encounter.

    fn settle_group(&mut self, id: Uuid) {
        self.row_changed(Owner::Rows(Table::Group(id)), &format!("group:{id}"));
    }

    /// A new group for this encounter, with a copy of `source`.
    pub fn start_owned_group(&mut self, source: Option<&RunGroup>) {
        let from = source.map(|group| self.group_label(group));
        let Some(draft) = &mut self.open.draft else {
            return;
        };
        let base = source.map_or("New group", |source| &source.name);
        let taken: BTreeSet<_> = draft
            .groups
            .iter()
            .map(|g| links::fold(g.title()))
            .collect();
        let name = matching_name(base, |name| taken.contains(&links::fold(name)));
        let mut group = Doc::new_group(&name, Some(draft.id));
        let id = group.id;
        if let Some(source) = source {
            group.notes.loaded(&source.notes);
            group.more.side.clone_from(&source.side);
            group.more.sides.clone_from(&source.sides);
            group.rows = rows_from_group(source, Row::member);
        }
        draft.add_to = source.is_none().then_some(id);
        let made = group.clone();
        draft.group_order.push(id);
        draft.groups.push(group);
        let name = from.filter(|label| label != base).unwrap_or(name);
        let (words, label) = match source {
            Some(_) => (format!("Copied “{name}” for later."), "Undo copy"),
            None => (format!("Added “{name}” for later."), "Undo add"),
        };
        self.row_done(
            Owner::Rows(Table::Group(id)),
            &format!("group:{id}"),
            words,
            format!("{label} {name}"),
            move |world| {
                let draft = world.open.draft.as_mut()?;
                let same = |group: &Doc<Team>| {
                    group.id == id
                        && group.typed.is_empty()
                        && **group == *made
                        && group.notes.as_str() == made.notes.as_str()
                };
                let at = draft.groups.iter().position(same)?;
                draft.groups.remove(at);
                draft.add_to.take_if(|target| *target == id);
                Some(())
            },
        );
        self.focus_group = Some(id);
        self.pane = NarrowPane::Roster;
    }

    pub fn edit_group(&mut self, id: Uuid, edit: impl FnOnce(&mut Doc<Team>)) {
        if let Some(group) = self.group_mut(id) {
            edit(group);
            self.unrecorded_edit();
            self.settle_group(id);
        }
    }

    pub fn add_here(&mut self, id: Uuid) {
        let Some(draft) = &mut self.open.draft else {
            return;
        };
        draft.add_to = (draft.add_to != Some(id)).then_some(id);
        if draft.add_to.is_some() {
            self.ask_focus_search();
        }
    }

    pub fn set_owner(&mut self, id: Uuid, to: Option<Uuid>) {
        let Some(group) = self.group(id) else { return };
        let (from, name) = (group.more.encounter.clone(), group.name.clone());
        let owner = to.map(EntryRef::id);
        if from == owner {
            return;
        }
        let owned = self.open.group.as_ref().is_none_or(|open| open.id != id);
        let to = to.and_then(|to| self.encounter_label(to));
        let to = to.unwrap_or_else(|| "any encounter".into());
        self.edit_group(id, |group| group.more.encounter.clone_from(&owner));
        if !owned {
            return;
        }
        if let Some(draft) = &mut self.open.draft {
            draft.add_to.take_if(|target| *target == id);
        }
        let name = if name.trim().is_empty() {
            "This group"
        } else {
            name.trim()
        };
        let words = format!("{name} moves to {to} when you save.");
        let label = format!("Undo move {name}");
        let object = format!("group:{id}");
        self.row_done(
            Owner::Rows(Table::Group(id)),
            &object,
            words,
            label,
            move |world| {
                let group = world.group_mut(id).filter(|g| g.more.encounter == owner);
                group?.more.encounter.clone_from(&from);
                Some(())
            },
        );
    }

    /// Keep the named file and put its edits back, just like the row Undo.
    pub(super) fn keep_group(&mut self, path: &Path) {
        let (Some(active), Some(draft)) = (&self.active, &self.open.draft) else {
            return;
        };
        let Some(group) = draft
            .deleted
            .iter()
            .find(|g| active.path.join(&g.path) == path)
        else {
            return;
        };
        let id = group.id;
        let object = format!("{}:group:{id}", draft.id);
        let step = self
            .open
            .row_acts
            .newest_first()
            .find(|act| act.object == object)
            .map(|act| act.id);
        if let Some(step) = step {
            design::acts::undo(self, |world| &mut world.open.row_acts, step);
        } else {
            // A long edit can outlive the row history.
            self.restore_group(id);
        }
    }

    fn restore_group(&mut self, id: Uuid) -> Option<()> {
        let draft = self.open.draft.as_mut()?;
        let gone = draft.deleted.iter().position(|group| group.id == id)?;
        let group = draft.deleted.remove(gone);
        draft.restore_card(group, &[]);
        Some(())
    }

    /// The group's file goes with the next save.
    pub fn delete_owned(&mut self, id: Uuid) {
        let Some(draft) = &mut self.open.draft else {
            return;
        };
        let Some(at) = draft.groups.iter().position(|group| group.id == id) else {
            return;
        };
        let group = draft.groups.remove(at);
        let words = if group.baseline.is_some() {
            "Save to delete the group file.".into()
        } else {
            format!("Removed “{}”.", group.name)
        };
        draft.deleted.push(group);
        let object = format!("group:{id}");
        let label = "Undo delete group".into();
        self.row_done(Owner::Groups, &object, words, label, move |world| {
            world.restore_group(id)
        });
    }

    /// The choice this table can edit. An encounter's rule takes priority over a group's.
    pub fn hostility(&self, table: Table, side: &str) -> Option<bool> {
        if !sides::custom(side) {
            return None;
        }
        let role = match table {
            Table::Group(id) => self.group(id)?.more.sides.role(side),
            Table::Roster => sides::encounter(&self.open.draft.as_ref()?.more.sides, side),
        };
        Some(role == Role::Foe)
    }

    pub fn set_hostility(&mut self, table: Table, side: &str, hostile: bool) {
        match table {
            Table::Group(id) => self.edit_group(id, |group| group.more.sides.set(side, hostile)),
            Table::Roster => self.edit_encounter(|draft| {
                sides::set(&mut draft.more.sides, side, hostile);
            }),
        }
    }

    /// The new name of the open group or encounter.
    pub fn rename(&mut self, words: &str) {
        match self.open.group.as_ref().map(|open| open.id) {
            Some(id) => self.edit_group(id, |group| words.clone_into(&mut group.name)),
            None => self.edit_encounter(|draft| words.clone_into(&mut draft.name)),
        }
    }

    /// `key`: that of the open group.
    pub fn set_default_side(&mut self, key: &str, side: &str) {
        let mut groups = self.all_groups();
        if let Some(id) = groups.find(|g| g.key.to_string() == key).map(|g| g.id) {
            drop(groups);
            let side = self.choose_side(Table::Group(id), side);
            self.edit_group(id, |group| group.more.side = side);
        }
    }

    pub fn edit_encounter(&mut self, edit: impl FnOnce(&mut Doc<Plan>)) {
        if let Some(draft) = &mut self.open.draft {
            edit(&mut draft.doc);
            self.unrecorded_edit();
        }
    }

    /// The notes of the draft that `key` names.
    pub fn edit_notes<T>(
        &mut self,
        key: Uuid,
        edit: impl FnOnce(&mut NoteBody) -> Option<T>,
    ) -> Option<T> {
        if let Some(draft) = &mut self.open.draft
            && draft.key == key
        {
            return edit(&mut draft.notes);
        }
        let group = self.open.all_groups_mut().find(|group| group.key == key)?;
        let (id, answer) = (group.id, edit(&mut group.notes)?);
        self.settle_group(id);
        Some(answer)
    }

    /// Whether the file the new link names can go again: nothing saved holds the link.
    pub fn check_note_link(
        &self,
        id: Uuid,
        base: splat_content_ui::note_editor::history::BodyRevision,
        link: &str,
    ) -> Result<(), crate::world::UnmakeError> {
        use crate::world::UnmakeError;
        fn part<M>(doc: &Doc<M>) -> (Uuid, &NoteBody, &str, Option<&str>, bool) {
            let conflict = doc.disk.change.is_some();
            (
                doc.id,
                &doc.notes,
                &doc.path,
                doc.baseline.as_deref(),
                conflict,
            )
        }
        let open = self.open.draft.iter().map(|draft| part(&draft.doc));
        let found = open
            .chain(self.all_groups().map(part))
            .find(|(doc, notes, ..)| *doc == id && notes.revision() == base);
        let Some(((_, _, path, baseline, conflict), active)) = found.zip(self.active.as_ref())
        else {
            return Err(UnmakeError::Ended(
                "The draft changed. The linked file stays.".into(),
            ));
        };
        let disk = disk::read(&active.path, path).map_err(UnmakeError::Retry)?;
        if conflict || disk.as_deref() != baseline {
            return Err(UnmakeError::Ended(format!(
                "{path} changed on disk. The linked file stays."
            )));
        }
        if baseline.is_some_and(|text| text.contains(link)) {
            return Err(UnmakeError::Ended(format!(
                "The link is saved in {path}. The linked file stays."
            )));
        }
        Ok(())
    }
}

/// What a saved group brings to a roster.
pub(super) fn group_rows(group: &RunGroup) -> Vec<Row> {
    rows_from_group(group, |id| Row {
        side: group.side.clone(),
        ..Row::slot(id, "enemies")
    })
}

fn rows_from_group(group: &RunGroup, make: impl Fn(Uuid) -> Row) -> Vec<Row> {
    group
        .members
        .iter()
        .map(|member| {
            let mut row = Row {
                count: RowCount::new(member.count),
                overrides: member.overrides.to_mapping(),
                ..make(member.entry.id)
            };
            if let Some(id) = crate::world::run_npc_id(&member.entry) {
                row.set_npc_id(id);
            }
            row
        })
        .collect()
}
