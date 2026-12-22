//! Edits of the open encounter and groups. Every row act leaves one result with Undo, which
//! refuses when the row changed since, or when its table was read again.

use super::*;

/// The roster of the open encounter, or the members of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    Roster,
    Group(Uuid),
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

/// What the DM typed that is not a value yet, by `row:field`.
pub(super) type Typed = BTreeMap<String, String>;

/// Whether this row holds words that are not a value yet.
pub(super) fn half_typed(typed: &Typed, key: &str) -> bool {
    let mine = |field: &String| {
        field
            .strip_prefix(key)
            .is_some_and(|rest| rest.starts_with(':'))
    };
    typed.keys().any(mine)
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

fn index(rows: &[Row], key: &str) -> Option<usize> {
    rows.iter().position(|row| row.key == key)
}

impl Encounters {
    pub fn all_groups(&self) -> impl Iterator<Item = &Doc<Team>> {
        let owned = self.open.draft.iter().flat_map(|draft| &draft.groups);
        self.open.group.iter().chain(owned)
    }

    fn all_groups_mut(&mut self) -> impl Iterator<Item = &mut Doc<Team>> {
        let owned = self
            .open
            .draft
            .iter_mut()
            .flat_map(|draft| &mut draft.groups);
        self.open.group.iter_mut().chain(owned)
    }

    pub fn group(&self, id: Uuid) -> Option<&Doc<Team>> {
        self.all_groups().find(|group| group.id == id)
    }

    pub fn group_mut(&mut self, id: Uuid) -> Option<&mut Doc<Team>> {
        self.all_groups_mut().find(|group| group.id == id)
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

    /// The opening of the note that holds this table. A read of the file again makes another.
    fn opening(&self, table: Table) -> Option<Uuid> {
        match table {
            Table::Roster => self.open.draft.as_ref().map(|draft| draft.key),
            Table::Group(id) => self.group(id).map(|group| group.key),
        }
    }

    /// The results of the open tables. Those of a table that was read again stay with that
    /// opening, and come back with it.
    pub fn row_results(&self) -> impl Iterator<Item = &design::acts::Act<Self>> {
        let groups = self.all_groups().map(|group| group.key);
        let open: Vec<_> = groups.chain(self.opening(Table::Roster)).collect();
        let open: Vec<_> = open.iter().map(Uuid::to_string).collect();
        let mine = move |object: &str| open.iter().any(|key| object.starts_with(key));
        let acts = self.open.row_acts.newest_first();
        acts.filter(move |act| Acts::is_refusal(act) || mine(&act.object))
    }

    /// The one way to leave a result of the open editor. `undo` answers `None` when the object
    /// changed since.
    pub(super) fn row_done(
        &mut self,
        table: Table,
        object: &str,
        words: String,
        label: String,
        undo: impl Fn(&mut Self) -> Option<()> + 'static,
    ) {
        let Some(opening) = self.opening(table) else {
            return;
        };
        let undo = move |world: &mut Self| {
            let mine = world.opening(table) == Some(opening);
            let done = mine.then(|| undo(world)).flatten();
            done.ok_or_else(|| CHANGED.into())
        };
        let object = format!("{opening}:{object}");
        self.open.row_acts.done(object, words, label, undo);
    }

    /// The object changed by other means: its result ends.
    pub(super) fn row_changed(&mut self, table: Table, object: &str) {
        if let Some(opening) = self.opening(table) {
            self.open.row_acts.changed(format!("{opening}:{object}"));
        }
    }

    pub(super) fn edit_row(&mut self, key: &str, edit: impl FnOnce(&mut Row)) {
        let Some(table) = self.table_of(key) else {
            return;
        };
        let Some((rows, _)) = self.rows_mut(table) else {
            return;
        };
        let Some(row) = rows.iter_mut().find(|row| row.key == key) else {
            return;
        };
        let before = row.clone();
        edit(row);
        if *row != before {
            self.row_changed(table, key);
            self.keep_sides();
        }
    }

    fn keep_sides(&mut self) {
        if let Some(draft) = &mut self.open.draft {
            draft.doc.include_sides(&Sides::default());
        }
    }

    /// The unfinished text of a row, or of a whole draft under its `key`.
    pub fn typed(&self, key: &str, field: &str) -> Option<&str> {
        let name = format!("{key}:{field}");
        let groups = self.all_groups().map(|group| &group.typed);
        let mut all = self
            .open
            .draft
            .iter()
            .map(|draft| &draft.typed)
            .chain(groups);
        all.find_map(|typed| typed.get(&name)).map(String::as_str)
    }

    fn half_typed(&self, key: &str) -> bool {
        let groups = self.all_groups().map(|group| &group.typed);
        let mut all = self
            .open
            .draft
            .iter()
            .map(|draft| &draft.typed)
            .chain(groups);
        all.any(|typed| half_typed(typed, key))
    }

    pub fn type_in(&mut self, key: &str, field: &str, words: Option<String>) {
        let mine =
            |typed: Uuid, rows: &[Row]| typed.to_string() == key || index(rows, key).is_some();
        let typed = match &mut self.open.draft {
            Some(draft) if mine(draft.key, &draft.rows) => &mut draft.doc.typed,
            _ => match self.all_groups_mut().find(|g| mine(g.key, &g.rows)) {
                Some(group) => &mut group.typed,
                None => return,
            },
        };
        let name = format!("{key}:{field}");
        match words {
            Some(words) => typed.insert(name, words),
            None => typed.remove(&name),
        };
        if let Some(Table::Group(id)) = self.table_of(key) {
            self.settle_group(id);
        }
    }

    pub fn set_count(&mut self, key: &str, count: &Result<i64, String>) {
        if let Ok(count) = count {
            let count = RowCount::new(u64::try_from(*count).unwrap_or(1));
            self.edit_row(key, |row| row.count = count);
        }
        self.type_in(key, "count", count.clone().err());
    }

    pub fn set_side(&mut self, key: &str, side: &str) {
        let side = side.trim().to_lowercase();
        if !side.is_empty() {
            self.edit_row(key, |row| row.side = side);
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
        row.map_or_else(String::new, |(row, snapshot)| row.name(snapshot))
    }

    /// Put `rows` in the table with one result for all of them.
    fn insert(
        &mut self,
        table: Table,
        at: usize,
        (rows, from): (Vec<Row>, &Sides),
        words: String,
        name: &str,
    ) {
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return;
        };
        let (object, added) = (first.key.clone(), last.key.clone());
        let Some((list, _)) = self.rows_mut(table) else {
            return;
        };
        list.splice(at..at, rows.iter().cloned());
        let mut brought = Mapping::new();
        if let Some(draft) = &mut self.open.draft {
            let known = draft.more.sides.clone();
            draft.doc.include_sides(from);
            let sides = draft.more.sides.iter();
            let new = sides.filter(|(side, _)| !known.contains_key(side));
            brought.extend(new.map(|(side, data)| (side.clone(), data.clone())));
        }
        self.row_added = Some(added);
        let label = format!("Undo add {name}");
        self.row_done(table, &object, words, label, move |world| {
            let (list, typed) = world.rows_mut(table)?;
            let as_made = |row: &Row| list.contains(row) && !half_typed(typed, &row.key);
            if !rows.iter().all(as_made) {
                return None;
            }
            list.retain(|row| !rows.contains(row));
            if let Some(draft) = &mut world.open.draft {
                draft.doc.drop_sides(&brought);
            }
            world.open.expanded = None;
            Some(())
        });
    }

    pub fn remove_row(&mut self, key: &str) {
        let name = self.row_title(key);
        let Some(table) = self.table_of(key) else {
            return;
        };
        let Some((rows, typed)) = self.rows_mut(table) else {
            return;
        };
        let Some(at) = index(rows, key) else { return };
        let place = Place::of(rows, at);
        let row = rows.remove(at);
        let prefix = format!("{key}:");
        let mut half = Typed::new();
        typed.retain(|field, words| {
            let mine = field.starts_with(&prefix);
            if mine {
                half.insert(field.clone(), words.clone());
            }
            !mine
        });
        self.open.expanded.take_if(|open| open.as_str() == key);
        let words = format!("Removed “{name}”.");
        let label = format!("Undo remove {name}");
        self.row_done(table, key, words, label, move |world| {
            let (rows, typed) = world.rows_mut(table)?;
            place.restore(rows, row.clone());
            typed.extend(half.clone());
            world.keep_sides();
            Some(())
        });
    }

    /// Take out a row that Splat made, with its result.
    pub(super) fn drop_row(&mut self, key: &str) {
        if let Some(table) = self.table_of(key) {
            self.row_changed(table, key);
            let (rows, _) = self.rows_mut(table).expect("the table of the row");
            rows.retain(|row| row.key != key);
        }
    }

    pub fn duplicate_row(&mut self, key: &str) {
        let (Some(row), Some(table)) = (self.row(key), self.table_of(key)) else {
            return;
        };
        let snapshot = self.snapshot.as_ref();
        let creature = snapshot.and_then(|s| s.creature(row.id_in(&s.catalogue)?));
        if !creature.is_some_and(|c| c.can_repeat()) {
            return;
        }
        let (copy, name) = (row.copy(), self.row_title(key));
        let at = index(self.rows(table), key).map_or(0, |at| at + 1);
        self.row_focus = Some(copy.key.clone());
        let rows = (vec![copy], &Sides::default());
        self.insert(table, at, rows, format!("Added “{name}”."), &name);
    }

    pub fn move_row(&mut self, key: &str, to: &RowMove) {
        let name = self.row_title(key);
        let Some(table) = self.table_of(key) else {
            return;
        };
        let Some((rows, _)) = self.rows_mut(table) else {
            return;
        };
        let Some(from) = index(rows, key) else { return };
        let to = match to {
            RowMove::Up => from.checked_sub(1),
            RowMove::Down => (from + 1 < rows.len()).then_some(from + 1),
            RowMove::Onto(target) => index(rows, target).filter(|to| *to != from),
        };
        let Some(to) = to else { return };
        let place = Place::of(rows, from);
        let row = rows.remove(from);
        rows.insert(to, row);
        self.row_focus = Some(key.to_owned());
        let moved = key.to_owned();
        let words = format!("Moved “{name}”.");
        let label = format!("Undo move {name}");
        self.row_done(table, key, words, label, move |world| {
            let (rows, _) = world.rows_mut(table)?;
            let row = rows.remove(index(rows, &moved)?);
            place.restore(rows, row);
            Some(())
        });
    }

    /// Give the row another creature, and with `all` each row that lost the same one.
    pub fn replace_creature(&mut self, key: &str, creature: Uuid, all: bool) {
        let (Some(snapshot), Some(table)) = (&self.snapshot, self.table_of(key)) else {
            return;
        };
        let Some(gone) = self.row(key).map(|row| row.creature.clone()) else {
            return;
        };
        let to = EntryRef::id(snapshot.stat_id(creature));
        let chosen = snapshot
            .creature(creature)
            .map_or_else(String::new, |creature| creature.name.clone());
        let name = self.row_title(key);
        let mut before = Vec::new();
        let mut after = Vec::new();
        for row in self.rows(table) {
            if row.key == key || all && row.creature == gone {
                let mut new = row.clone();
                new.creature = Some(to.clone());
                new.party_slot = None;
                if table == Table::Roster {
                    let old = row.name(snapshot);
                    new.overrides.insert("name".into(), old.into());
                }
                before.push(row.clone());
                after.push(new);
            }
        }
        self.swap_rows(table, &after);
        self.open.expanded = None;
        let words = match after.len() {
            1 => format!("Replaced “{name}” with {chosen}."),
            count => format!("Replaced {count} “{name}” rows with {chosen}."),
        };
        let label = format!("Undo replace {name}");
        self.row_done(table, key, words, label, move |world| {
            let same = |row| world.rows(table).contains(row);
            after.iter().all(same).then_some(())?;
            world.swap_rows(table, &before);
            Some(())
        });
    }

    pub(super) fn swap_rows(&mut self, table: Table, new: &[Row]) {
        if let Some((rows, _)) = self.rows_mut(table) {
            for row in new {
                if let Some(at) = index(rows, &row.key) {
                    rows[at] = row.clone();
                }
            }
        }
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
        let on_roster = || {
            let snapshot = self.snapshot.as_ref();
            snapshot.is_some_and(|snapshot| creature.in_rows(self.rows(table), snapshot))
        };
        creature.unavailable.clone().or_else(|| {
            (table == Table::Roster && on_roster()).then(|| "Already in the roster.".into())
        })
    }

    pub fn add_creature(&mut self, roster: Roster, id: Uuid, separate: bool) -> Option<String> {
        let creature = self.snapshot.as_ref()?.creature(id)?;
        let table = self.add_table(roster)?;
        if let Some(why) = self.cannot_add(table, creature) {
            return Some(why);
        }
        let (name, party) = (creature.name.clone(), creature.party);
        let (stat, more) = (creature.stat, creature.can_repeat() && !separate);
        let mut row = match table {
            Table::Roster => Row::slot(stat.unwrap_or(id), if party { "party" } else { "enemies" }),
            Table::Group(_) => Row::member(stat.unwrap_or(id)),
        };
        if stat.is_some() {
            row.overrides.insert("name".into(), name.as_str().into());
        }
        self.put(table, row, &name, more);
        if !party {
            self.recent.retain(|other| *other != id);
            self.recent.insert(0, id);
            self.recent.truncate(12);
        }
        self.focus_search = true;
        None
    }

    /// Add a creature that the last read of the campaign may not hold yet.
    pub(super) fn add_new(&mut self, table: Table, id: Uuid, name: &str) {
        let row = match table {
            Table::Roster => Row::slot(id, "enemies"),
            Table::Group(_) => Row::member(id),
        };
        self.put(table, row, name, true);
    }

    /// Add `row`, or with `more` count up the last row when it is the same creature.
    fn put(&mut self, table: Table, new: Row, name: &str, more: bool) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let place = match table {
            Table::Roster => String::new(),
            Table::Group(id) => self
                .group(id)
                .map(|group| group.title())
                .filter(|name| !name.is_empty())
                .map_or_else(String::new, |name| format!(" to {name}")),
        };
        let rows = self.rows(table);
        // The next Save puts the copy in this row: it cannot take one more.
        let copy = self.copy_target();
        let copying = |row: &Row| matches!(&copy, Some(CopyTo::Row(key)) if *key == row.key);
        let id = new.creature.as_ref().and_then(|creature| creature.id);
        let last = rows.last().filter(|last| {
            more && !copying(last)
                && !self.half_typed(&last.key)
                && id.is_some_and(|id| last.takes_one_more(id, &snapshot.catalogue))
        });
        let Some(last) = last else {
            let words = format!("Added “{name}”{place}.");
            let at = rows.len();
            self.insert(table, at, (vec![new], &Sides::default()), words, name);
            return;
        };
        let mut row = last.clone();
        let count = row.count.brings("") + 1;
        row.count = RowCount::new(count);
        self.swap_rows(table, std::slice::from_ref(&row));
        self.row_added = Some(row.key.clone());
        let words = format!("Added “{name}”{place}. Count is now {count}.");
        let label = format!("Undo add {name}");
        self.row_done(table, &row.key.clone(), words, label, move |world| {
            world.rows(table).contains(&row).then_some(())?;
            let count = RowCount::new(count - 1);
            let row = row.clone();
            world.swap_rows(table, &[Row { count, ..row }]);
            Some(())
        });
    }

    pub fn add_party(&mut self) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let here = |id| {
            let mut rows = self.rows(Table::Roster).iter();
            rows.any(|row| row.id_in(&snapshot.catalogue) == Some(id))
        };
        let missing = snapshot.run_party().iter().map(|member| member.entry.id);
        let rows: Vec<_> = missing
            .filter(|id| !here(*id))
            .map(|id| Row::slot(id, "party"))
            .collect();
        let at = self.rows(Table::Roster).len();
        let rows = (rows, &Sides::default());
        self.insert(Table::Roster, at, rows, "Added the party.".into(), "party");
        self.focus_search = true;
    }

    pub fn set_party_member(&mut self, id: Uuid, include: bool) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut rows = self.rows(Table::Roster).iter();
        let row = rows.find(|row| row.id_in(&snapshot.catalogue) == Some(id));
        match (include, row.map(|row| row.key.clone())) {
            (false, Some(key)) => self.remove_row(&key),
            (true, None) => {
                let name = snapshot.creature(id).map(|c| c.name.clone());
                let Some(name) = name else { return };
                let row = Row::slot(id, "party");
                let at = self.rows(Table::Roster).len();
                self.insert(
                    Table::Roster,
                    at,
                    (vec![row], &Sides::default()),
                    format!("Added “{name}”."),
                    &name,
                );
            }
            _ => {}
        }
    }

    pub fn add_saved_group(&mut self, group: &RunGroup) {
        if group.problem.is_some() || self.open.draft.is_none() {
            return;
        }
        let rows = (group_rows(group), &group.sides);
        let words = format!("Added “{}” to the roster.", group.name);
        let at = self.rows(Table::Roster).len();
        let name = format!("{} to the roster", group.name);
        self.insert(Table::Roster, at, rows, words, &name);
    }

    // The groups of the open encounter.

    fn settle_group(&mut self, id: Uuid) {
        self.row_changed(Table::Roster, &format!("group:{id}"));
    }

    pub fn new_owned_group(&mut self) {
        self.start_owned_group(None);
    }

    /// A new group for this encounter, with a copy of `source`.
    pub fn start_owned_group(&mut self, source: Option<&RunGroup>) {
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
            group.rows = source
                .members
                .iter()
                .map(|member| Row {
                    count: RowCount::new(member.count),
                    overrides: member.overrides.to_mapping(),
                    ..Row::member(member.entry.id)
                })
                .collect();
        }
        draft.add_to = source.is_none().then_some(id);
        let made = group.clone();
        draft.groups.push(group);
        if source.is_some() {
            let words = format!("Copied “{name}” for later.");
            let label = format!("Undo copy {name}");
            let object = format!("group:{id}");
            self.row_done(Table::Roster, &object, words, label, move |world| {
                let groups = &mut world.open.draft.as_mut()?.groups;
                let same = |group: &Doc<Team>| {
                    group.id == id
                        && group.typed.is_empty()
                        && **group == *made
                        && group.notes.as_str() == made.notes.as_str()
                };
                let at = groups.iter().position(same)?;
                groups.remove(at);
                Some(())
            });
        }
        self.focus_group = Some(id);
        self.pane = NarrowPane::Roster;
    }

    pub fn edit_group(&mut self, id: Uuid, edit: impl FnOnce(&mut Doc<Team>)) {
        if let Some(group) = self.group_mut(id) {
            edit(group);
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
        self.row_done(Table::Roster, &object, words, label, move |world| {
            let group = world.group_mut(id).filter(|g| g.more.encounter == owner);
            group?.more.encounter.clone_from(&from);
            Some(())
        });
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
        self.row_done(Table::Roster, &object, words, label, move |world| {
            let draft = world.open.draft.as_mut()?;
            let gone = draft.deleted.iter().position(|group| group.id == id)?;
            let group = draft.deleted.remove(gone);
            draft.groups.push(group);
            Some(())
        });
    }

    /// Whether a side of the DM's own fights the party.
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
            Table::Roster => {
                if let Some(draft) = &mut self.open.draft {
                    sides::set(&mut draft.more.sides, side, hostile);
                }
            }
        }
    }

    pub fn edit_encounter(&mut self, edit: impl FnOnce(&mut Doc<Plan>)) {
        if let Some(draft) = &mut self.open.draft {
            edit(&mut draft.doc);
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
        let group = self.all_groups_mut().find(|group| group.key == key)?;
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

/// What a saved group brings to a roster. A party side joins one by one.
pub(super) fn group_rows(group: &RunGroup) -> Vec<Row> {
    let mut rows = Vec::new();
    for member in &group.members {
        let side = member.overrides.side.as_deref().unwrap_or(&group.side);
        let party = row_count::is_party(side);
        for _ in 0..if party { member.count } else { 1 } {
            rows.push(Row {
                side: group.side.clone(),
                count: RowCount::new(if party { 1 } else { member.count }),
                overrides: member.overrides.to_mapping(),
                ..Row::slot(member.entry.id, "enemies")
            });
        }
    }
    rows
}
