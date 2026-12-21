//! A group’s fields, a creature’s Changes and the encounter’s own groups.

#![warn(deprecated)]
use super::*;
use crate::encounters::model::NoteField;
use crate::encounters::{Draft, Template, Templates};
use crate::state_context::StateContext;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupAt {
    Open,
    Owned(usize),
}

impl GroupAt {
    fn draft_mut<'a>(
        self,
        open: &'a mut Option<GroupDraft>,
        encounter: &'a mut Option<Draft>,
    ) -> Option<&'a mut GroupDraft> {
        match self {
            Self::Open => open.as_mut(),
            Self::Owned(index) => encounter.as_mut()?.groups.get_mut(index),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemberTarget {
    at: GroupAt,
    id: Uuid,
}

impl MemberTarget {
    fn new(at: GroupAt, member: &MemberDraft) -> Self {
        Self {
            at,
            id: member.id.0,
        }
    }

    pub fn group(self) -> GroupAt {
        self.at
    }

    fn index(self, group: &GroupDraft) -> Option<usize> {
        group
            .setup
            .members
            .iter()
            .position(|member| member.id.0 == self.id)
    }

    fn resolve(self, page: &Encounters) -> Option<(&GroupDraft, &MemberDraft)> {
        let group = page.group_at(self.at)?;
        let member = group.setup.members.get(self.index(group)?)?;
        Some((group, member))
    }

    fn resolve_mut<'a>(
        self,
        open: &'a mut Option<GroupDraft>,
        encounter: &'a mut Option<Draft>,
    ) -> Option<(&'a mut GroupDraft, usize)> {
        let group = self.at.draft_mut(open, encounter)?;
        let index = self.index(group)?;
        Some((group, index))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChangesOf {
    Row(String),
    Member(MemberTarget),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeHow {
    Same,
    Set,
    Add,
}

impl ChangeHow {
    fn of(value: Option<Change>) -> Self {
        match value {
            None => Self::Same,
            Some(Change::Set(_)) => Self::Set,
            Some(Change::Add(_)) => Self::Add,
        }
    }
}

pub struct ChangeRowView {
    pub label: &'static str,
    pub how: ChangeHow,
    pub inherited: Option<i64>,
    pub effective: Option<i64>,
    pub pending: Option<String>,
    pub can_set: bool,
    pub number: i64,
    pub range: RangeInclusive<i64>,
    pub preview: Option<String>,
    pub fault: Option<String>,
}

pub enum SideView {
    Hidden,
    Row { side: String, sides: Vec<String> },
    Group { side: String, changed: bool },
}

pub struct ChangesForm {
    pub key: String,
    pub title: String,
    pub unreadable: Option<String>,
    pub top_fault: Option<String>,
    pub name: String,
    pub name_hint: String,
    pub name_fault: Option<String>,
    pub rows: Vec<ChangeRowView>,
    pub side: SideView,
    pub conditions: Option<Vec<String>>,
    pub note: String,
    pub loot: Option<String>,
    pub loot_name: String,
}

#[derive(Clone, Debug)]
pub enum ChangeEdit {
    Name(String),
    Note(String),
    How(&'static str, ChangeHow, Option<i64>),
    Number(&'static str, ChangeHow, Result<i64, String>),
    Side(Option<String>),
    Condition(String),
    AddCondition(String),
    RemoveCondition(String),
    Loot(Option<String>),
}

const STATS: [(&str, &str); 6] = [
    ("Maximum HP", "max_hp"),
    ("AC", "armor_class"),
    ("Initiative bonus", "initiative_bonus"),
    ("Attack bonus", "attack_bonus"),
    ("Damage bonus", "damage_bonus"),
    ("Speed", "speed"),
];

fn ranges(label: &str) -> (Option<RangeInclusive<i64>>, RangeInclusive<i64>) {
    match label {
        "Maximum HP" => (Some(1..=1_000_000), -1_000_000..=1_000_000),
        "AC" | "Speed" => (Some(0..=1000), -1000..=1000),
        "Initiative bonus" => (Some(-1000..=1000), -1000..=1000),
        _ => (None, -1000..=1000),
    }
}

fn value_of(overrides: &Overrides, label: &str) -> Option<Change> {
    match label {
        "Maximum HP" => overrides.max_hp,
        "AC" => overrides.armor_class,
        "Initiative bonus" => overrides.initiative_bonus,
        "Speed" => overrides.speed,
        "Attack bonus" => overrides.attack_bonus.map(Change::Add),
        "Damage bonus" => overrides.damage_bonus.map(Change::Add),
        _ => None,
    }
}

fn set_value(overrides: &mut Overrides, label: &str, value: Option<Change>) {
    let amount = value.and_then(|change| match change {
        Change::Add(amount) => Some(amount),
        Change::Set(_) => None,
    });
    match label {
        "Maximum HP" => overrides.max_hp = value,
        "AC" => overrides.armor_class = value,
        "Initiative bonus" => overrides.initiative_bonus = value,
        "Speed" => overrides.speed = value,
        "Attack bonus" => overrides.attack_bonus = amount,
        "Damage bonus" => overrides.damage_bonus = amount,
        _ => {}
    }
}

fn stat_key(label: &str) -> Option<&'static str> {
    STATS
        .iter()
        .find_map(|&(name, key)| (name == label).then_some(key))
}

fn unfinished<'a>(fields: &'a Mapping, key: &str) -> Option<(ChangeHow, &'a str)> {
    let field = fields.get(key)?.as_mapping().filter(|m| m.len() == 1)?;
    if let Some(words) = field.get("set") {
        Some((ChangeHow::Set, words.as_str()?))
    } else {
        Some((ChangeHow::Add, field.get("add")?.as_str()?))
    }
}

fn input<'a>(
    pending: &'a Mapping,
    key: &str,
    value: Option<Change>,
) -> (ChangeHow, Option<&'a str>) {
    match unfinished(pending, key) {
        Some((how, words)) => (how, Some(words)),
        None => (ChangeHow::of(value), None),
    }
}

pub(in crate::encounters) fn checked_changes(block: &Mapping) -> Result<Overrides, String> {
    Overrides::parse(block).map_err(|reason| {
        for (label, key) in STATS {
            if unfinished(block, key).is_some() {
                let stat = match label {
                    "AC" => "AC".to_owned(),
                    "Maximum HP" => "maximum HP".to_owned(),
                    _ => label.to_lowercase(),
                };
                return format!("Correct the {stat} change before saving.");
            }
        }
        reason
    })
}

pub(in crate::encounters) fn editing(block: &Mapping) -> Result<(Overrides, Mapping), String> {
    Overrides::parse(block)
        .map(|values| (values, Mapping::new()))
        .or_else(|_| split_unfinished(block))
}

fn split_unfinished(block: &Mapping) -> Result<(Overrides, Mapping), String> {
    let mut fields = block.clone();
    let mut pending = Mapping::new();
    for (label, key) in STATS {
        if let Some((how, _)) = unfinished(&fields, key)
            && (how == ChangeHow::Add || ranges(label).0.is_some())
            && let Some(value) = fields.remove(key)
        {
            pending.insert(key.into(), value);
        }
    }
    let name = fields
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| name.chars().count() > MAX_NAME)
        .map(str::to_owned);
    if name.is_some() {
        fields.remove("name");
    }
    let mut values = Overrides::parse(&fields)?;
    if name.is_some() {
        values.name = name;
    }
    Ok((values, pending))
}

pub fn changes_form(
    key: &str,
    block: &Mapping,
    entry: &Entry,
    side: &str,
    sides: Option<&[String]>,
) -> ChangesForm {
    let draft = editing(block);
    let shown = preview_name(
        draft.as_ref().ok().map(|(values, _)| values),
        entry.name.clone(),
    );
    let mut form = ChangesForm {
        key: key.to_owned(),
        title: format!("Changes for {shown}"),
        unreadable: None,
        top_fault: None,
        name: String::new(),
        name_hint: entry.name.clone(),
        name_fault: None,
        rows: Vec::new(),
        side: SideView::Hidden,
        conditions: None,
        note: String::new(),
        loot: None,
        loot_name: shown,
    };
    let (overrides, pending) = match draft {
        Ok(overrides) => overrides,
        Err(error) => {
            form.unreadable = Some(format!("{error} Repair it in Library → Campaign only."));
            return form;
        }
    };
    let base = Base::of(entry, side);
    let linked = entry.fields.contains_key("splat_external");
    let inherited = Overrides::default().resolve(&base).ok();
    form.rows = STATS
        .iter()
        .filter(|&&(label, key)| {
            label != "Maximum HP"
                || !linked
                || overrides.max_hp.is_some()
                || pending.contains_key(key)
        })
        .map(|&(label, key)| {
            let value = value_of(&overrides, label);
            let mut preview = Overrides::default();
            set_value(&mut preview, label, value);
            let (set, add) = ranges(label);
            let read = |stats: &Resolved| match label {
                "Maximum HP" => stats.max_hp,
                "AC" => stats.armor_class,
                "Initiative bonus" => stats.initiative_bonus,
                "Speed" => stats.speed,
                _ => None,
            };
            let (how, pending) = input(&pending, key, value);
            let resolved = preview.resolve(&base);
            ChangeRowView {
                label,
                how,
                inherited: inherited.as_ref().and_then(read),
                effective: resolved
                    .as_ref()
                    .ok()
                    .and_then(read)
                    .filter(|n| set.as_ref().is_some_and(|range| range.contains(n))),
                pending: pending.map(str::to_owned),
                can_set: set.is_some(),
                number: match value {
                    Some(Change::Set(number) | Change::Add(number)) => number,
                    None => 0,
                },
                range: if how == ChangeHow::Set {
                    set.unwrap_or(0..=0)
                } else {
                    add
                },
                preview: preview
                    .rows(&base)
                    .first()
                    .map(crate::encounter_run::change_preview),
                fault: resolved.err().map(|e| override_error(&e)),
            }
        })
        .collect();
    form.top_fault = overrides
        .resolve_for(entry, side)
        .err()
        .filter(|_| form.rows.iter().all(|row| row.fault.is_none()))
        .map(|error| override_error(&error));
    form.side = match sides {
        Some(_) if overrides.side.is_none() => SideView::Hidden,
        Some(sides) => SideView::Row {
            side: overrides.side.clone().unwrap_or_default(),
            sides: sides.to_vec(),
        },
        None => SideView::Group {
            side: overrides.side.clone().unwrap_or_else(|| side.to_owned()),
            changed: overrides.side.is_some(),
        },
    };
    form.conditions =
        (!linked || !overrides.conditions.is_empty()).then(|| overrides.conditions.clone());
    form.name = overrides.name.clone().unwrap_or_default();
    if form.name.chars().count() > MAX_NAME {
        form.name_fault = Some(format!(
            "Shorten the display name to {MAX_NAME} characters or fewer."
        ));
    }
    form.note = overrides.note.clone().unwrap_or_default();
    form.loot = overrides.loot.clone();
    form
}

pub fn apply_change(block: &mut Mapping, edit: ChangeEdit) -> bool {
    let Ok((mut overrides, mut pending)) = editing(block) else {
        return false;
    };
    let before = overrides.clone();
    let unfinished = pending.clone();
    match edit {
        ChangeEdit::Name(words) => {
            overrides.name = (!words.trim().is_empty()).then_some(words);
        }
        ChangeEdit::Note(words) => overrides.note = (!words.trim().is_empty()).then_some(words),
        ChangeEdit::How(label, how, _) | ChangeEdit::Number(label, how, _) => {
            let Some(key) = stat_key(label) else {
                return false;
            };
            let (current, _) = input(&pending, key, value_of(&overrides, label));
            let number = match edit {
                ChangeEdit::How(_, _, effective) if how != current => match how {
                    ChangeHow::Set => Some(effective.ok_or_else(String::new)),
                    ChangeHow::Add => Some(Ok(1)),
                    ChangeHow::Same => None,
                },
                ChangeEdit::Number(_, _, result) if how == current => Some(result),
                _ => return false,
            };
            pending.remove(key);
            let value = match (how, number) {
                (ChangeHow::Set, Some(Ok(n))) => Some(Change::Set(n)),
                (ChangeHow::Add, Some(Ok(n))) => Some(Change::Add(n)),
                (_, Some(Err(words))) => {
                    let operation = if how == ChangeHow::Set { "set" } else { "add" };
                    let field = Mapping::from_iter([(operation.into(), words.into())]);
                    pending.insert(key.into(), Value::Mapping(field));
                    None
                }
                _ => None,
            };
            set_value(&mut overrides, label, value);
        }
        ChangeEdit::Side(side) => {
            overrides.side = side
                .map(|side| side.trim().to_lowercase())
                .filter(|side| !side.is_empty());
        }
        ChangeEdit::Condition(name) => {
            match overrides
                .conditions
                .iter()
                .position(|c| same_condition(c, &name))
            {
                Some(at) => {
                    overrides.conditions.remove(at);
                }
                None => overrides.conditions.push(name),
            }
        }
        ChangeEdit::AddCondition(text) => {
            let text = text.trim();
            if !text.is_empty() && !overrides.conditions.iter().any(|c| same_condition(c, text)) {
                overrides.conditions.push(text.to_owned());
            }
        }
        ChangeEdit::RemoveCondition(name) => overrides.conditions.retain(|c| *c != name),
        ChangeEdit::Loot(loot) => overrides.loot = loot,
    }
    let changed = overrides != before || pending != unfinished;
    if changed {
        *block = overrides.to_mapping();
        block.extend(pending);
    }
    changed
}

pub(super) fn entry_of<'a>(snapshot: &'a Snapshot, reference: &EntryRef) -> Option<&'a Entry> {
    snapshot
        .catalogue
        .resolve_ref(reference)
        .ok()
        .and_then(|id| snapshot.catalogue.entries.get(&id))
        .map(|item| &item.entry)
}

pub struct GroupFields {
    pub id: Uuid,
    pub side: String,
    pub belongs: Option<Uuid>,
    pub belongs_words: String,
    pub belongs_help: Option<&'static str>,
    pub belongs_fault: Option<&'static str>,
    pub count: usize,
    pub heading: String,
    pub members: Vec<MemberRow>,
    pub unread: Vec<crate::encounters::RosterFault>,
    pub unread_source: Option<(std::path::PathBuf, String)>,
    pub notes: NoteField,
}

pub struct MemberProblem {
    pub words: String,
    pub error: bool,
    pub check_packages: bool,
}

pub struct MemberRow {
    pub creature: Option<Uuid>,
    pub target: MemberTarget,
    pub index: usize,
    pub number: usize,
    pub name: String,
    pub parts: Vec<(String, crate::design::Color, bool)>,
    pub count: u64,
    pub rejected_count: Option<String>,
    pub missing: bool,
    pub first: bool,
    pub last: bool,
    pub key: String,
    pub open: bool,
    pub change_word: Option<String>,
    pub fault: Option<MemberProblem>,
    pub change_fault: Option<String>,
    pub change_rows: Vec<(String, String, bool)>,
    pub edit_word: &'static str,
    pub edit_name: String,
}

pub struct BelongsMatches {
    held: splat_session_records::encounters::Held,
    skip: Option<usize>,
    own: Option<Uuid>,
}

#[derive(Clone, PartialEq)]
pub struct BelongsRevision(Option<design::memo::Revision>, Option<(Uuid, String)>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BelongsDetail {
    File(String),
    Unsaved,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BelongsRow {
    pub id: Uuid,
    pub name: String,
    pub detail: Option<BelongsDetail>,
}

impl BelongsRow {
    fn choice(
        templates: Option<&Templates>,
        open: Option<(Uuid, &str)>,
        row: Option<&Template>,
    ) -> Option<Self> {
        let (id, name) = row.map(|t| (t.id, t.name.as_str())).or(open)?;
        let file = row.or_else(|| templates?.first_with_id(id));
        let same = usize::from(file.is_some_and(|t| t.name == name));
        let clash = templates.is_some_and(|all| all.named_count(name) > same)
            || open.is_some_and(|(other, words)| other != id && words == name);
        Some(Self {
            id,
            name: name.to_owned(),
            detail: clash.then(|| {
                file.map_or(BelongsDetail::Unsaved, |t| {
                    BelongsDetail::File(t.path.clone())
                })
            }),
        })
    }

    fn selected(
        templates: Option<&Templates>,
        open: Option<(Uuid, &str)>,
        id: Uuid,
    ) -> Option<String> {
        let row = if open.is_some_and(|(own, _)| own == id) {
            None
        } else {
            Some(templates?.first_with_id(id)?)
        };
        let Self { name, detail, .. } = Self::choice(templates, open, row)?;
        Some(match detail {
            Some(BelongsDetail::File(path)) => Self::with_file(&name, &path),
            Some(BelongsDetail::Unsaved) => format!("{name} · Not saved yet"),
            None => name,
        })
    }

    pub(crate) fn saved_label(templates: &Templates, row: &Template) -> Option<String> {
        (templates.named_count(&row.name) > 1).then(|| Self::with_file(&row.name, &row.path))
    }

    fn with_file(name: &str, path: &str) -> String {
        let extra = design::layout::picker_folder(path, name).unwrap_or(path);
        format!("{name} · {extra}")
    }
}

impl BelongsMatches {
    pub fn len(&self) -> usize {
        self.held.len() - usize::from(self.skip.is_some()) + usize::from(self.own.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn place(&self, row: usize) -> Option<Option<usize>> {
        let saved = self.held.len() - usize::from(self.skip.is_some());
        if row >= saved {
            return (row == saved && self.own.is_some()).then_some(None);
        }
        let row = match self.skip {
            Some(skip) if row >= skip => row + 1,
            _ => row,
        };
        self.held.at(row).map(Some)
    }
}

impl Encounters {
    fn belongs_open(&self, at: GroupAt) -> Option<(Uuid, &str)> {
        match at {
            GroupAt::Open => None,
            GroupAt::Owned(_) => self
                .draft
                .as_ref()
                .map(|encounter| (encounter.id, encounter.name.as_str())),
        }
    }

    pub fn belongs_revision(&self, at: GroupAt) -> BelongsRevision {
        BelongsRevision(
            self.snapshot
                .as_ref()
                .map(|snapshot| snapshot.templates.revision()),
            self.belongs_open(at)
                .map(|(id, name)| (id, name.to_owned())),
        )
    }

    pub fn belongs_find(&self, at: GroupAt, words: &str) -> BelongsMatches {
        let open = self.belongs_open(at);
        let own = open
            .filter(|(_, name)| name.to_lowercase().contains(words))
            .map(|(id, _)| id);
        let templates = self.snapshot.as_ref().map(|snapshot| &snapshot.templates);
        let held = templates.map_or_else(
            || Templates::default().holding(words),
            |templates| templates.holding(words),
        );
        let skip = open
            .zip(templates)
            .and_then(|((id, _), templates)| templates.place_of(id))
            .and_then(|place| held.row_of(place));
        BelongsMatches { held, skip, own }
    }

    pub fn belongs_rows(
        &self,
        at: GroupAt,
        matches: &BelongsMatches,
        range: std::ops::Range<usize>,
    ) -> Vec<BelongsRow> {
        let templates = self.snapshot.as_ref().map(|snapshot| &snapshot.templates);
        let open = self.belongs_open(at);
        range
            .filter_map(|row| {
                let saved = match matches.place(row)? {
                    Some(place) => Some(&templates?[place]),
                    None => None,
                };
                BelongsRow::choice(templates, open, saved)
            })
            .collect()
    }

    pub fn belongs_position(
        &self,
        at: GroupAt,
        matches: &BelongsMatches,
        id: Uuid,
    ) -> Option<usize> {
        if matches.own == Some(id) && self.belongs_open(at).is_some_and(|(open, _)| open == id) {
            return Some(matches.len() - 1);
        }
        let place = self.snapshot.as_ref()?.templates.place_of(id)?;
        let row = matches.held.row_of(place)?;
        match matches.skip {
            Some(skip) if row == skip => None,
            Some(skip) if row > skip => Some(row - 1),
            _ => Some(row),
        }
    }
}

fn row_key(draft: Uuid, slot: &str) -> String {
    format!("{draft}:{slot}")
}

pub fn change_loot_key(form: &str) -> String {
    format!("changes:{form}")
}

pub fn encounter_loot_key(draft: Uuid) -> String {
    format!("encounter:{draft}")
}

impl Encounters {
    pub fn pending_choice(
        &self,
        pending: impl Fn(&str) -> bool,
    ) -> Option<(ChangesOf, String, String)> {
        let snapshot = self.snapshot.as_ref()?;
        let shown = self.draft.as_ref().filter(|_| self.group_draft.is_none());
        if let Some(draft) = shown {
            for slot in &draft.setup.roster {
                let key = row_key(draft.results_key.id(), &slot.key);
                if pending(&key) {
                    return Some((
                        ChangesOf::Row(slot.key.clone()),
                        key,
                        super::super::shown_row_name(slot, snapshot),
                    ));
                }
            }
        }
        let groups = self
            .group_draft
            .iter()
            .map(|group| (GroupAt::Open, group))
            .chain(shown.into_iter().flat_map(|draft| {
                draft
                    .groups
                    .iter()
                    .enumerate()
                    .map(|(index, group)| (GroupAt::Owned(index), group))
            }));
        for (at, group) in groups {
            for member in &group.setup.members {
                let key = member_key(member);
                if pending(&key) {
                    let name = entry_of(snapshot, &member.creature).map_or_else(
                        || group.name(),
                        |entry| shown_name(&member.overrides, entry.name.clone()),
                    );
                    return Some((ChangesOf::Member(MemberTarget::new(at, member)), key, name));
                }
            }
        }
        None
    }

    pub fn encounter_loot_owner(&self) -> Option<String> {
        self.draft
            .as_ref()
            .map(|draft| encounter_loot_key(draft.results_key.id()))
    }

    pub fn encounter_loot(&self) -> &[String] {
        self.draft
            .as_ref()
            .map_or(&[], |draft| draft.loot.as_slice())
    }

    pub fn loot_watches(
        &self,
    ) -> std::collections::HashMap<String, super::super::results_key::KeyWatch> {
        let mut watches = std::collections::HashMap::new();
        if let Some(draft) = &self.draft {
            let id = draft.results_key.id();
            watches.insert(encounter_loot_key(id), draft.results_key.watch());
            for slot in &draft.setup.roster {
                let key = row_key(id, &slot.key);
                watches.insert(change_loot_key(&key), draft.results_key.watch());
            }
        }
        let owned = self.draft.iter().flat_map(|draft| &draft.groups);
        for group in self.group_draft.iter().chain(owned) {
            for member in &group.setup.members {
                let key = member_key(member);
                watches.insert(change_loot_key(&key), group.results_watch());
            }
        }
        watches
    }

    pub fn loot_watch(&self, changes: Option<&ChangesOf>) -> super::super::results_key::KeyWatch {
        match changes {
            Some(ChangesOf::Member(target)) => {
                target.resolve(self).map(|(group, _)| group.results_watch())
            }
            Some(ChangesOf::Row(_)) | None => self.draft.as_ref().map(|d| d.results_key.watch()),
        }
        .unwrap_or_default()
    }

    pub fn take_added_row(&mut self, narrow: bool) -> Option<String> {
        if narrow
            && matches!(
                self.narrow_pane(),
                crate::encounters::model::NarrowPane::Add
            )
        {
            return None;
        }
        if let Some(draft) = &mut self.draft {
            return draft.reveal_added.take().or_else(|| {
                draft
                    .groups
                    .iter_mut()
                    .find_map(|group| group.reveal_added.take())
            });
        }
        self.group_draft.as_mut()?.reveal_added.take()
    }

    pub fn take_row_focus(&mut self) -> Option<String> {
        self.row_focus.take()
    }

    pub fn has_open_form(&self) -> bool {
        self.expanded.is_some()
    }

    pub fn row_owner(&self, of: &ChangesOf) -> Option<Uuid> {
        match of {
            ChangesOf::Row(_) => Some(self.draft.as_ref()?.results_key.id()),
            ChangesOf::Member(target) => Some(self.group_at(target.at)?.results_key()),
        }
    }

    fn group_at(&self, at: GroupAt) -> Option<&GroupDraft> {
        match at {
            GroupAt::Open => self.group_draft.as_ref(),
            GroupAt::Owned(index) => self.draft.as_ref()?.groups.get(index),
        }
    }

    pub fn hostility(&self, group: Option<GroupAt>, side: &str) -> Option<bool> {
        if !sides::custom(side) {
            return None;
        }
        let role = match group {
            Some(at) => self.group_at(at)?.setup.sides.role(side),
            None => sides::encounter(&self.draft.as_ref()?.setup.sides, side),
        };
        Some(role == Role::Foe)
    }

    pub fn set_hostility(&mut self, group: Option<GroupAt>, side: &str, hostile: bool) {
        match group {
            Some(at) => self.edit_group_at(at, |group| {
                group.0.setup.sides.set(side, hostile);
                group.0.touch();
            }),
            None => {
                if let Some(draft) = &mut self.draft {
                    sides::set(&mut draft.setup.sides, side, hostile);
                    self.difficulty = None;
                }
            }
        }
    }

    pub(super) fn group_fields_at(
        &self,
        at: GroupAt,
        sources: Option<&crate::loot_editor::Sources>,
    ) -> Option<GroupFields> {
        let draft = self.group_at(at)?;
        let snapshot = self.snapshot.as_ref();
        let open = self.belongs_open(at);
        let current = draft
            .setup
            .encounter
            .as_ref()
            .and_then(|reference| reference.id);
        let templates = snapshot.map(|s| &s.templates);
        let found = current.and_then(|id| BelongsRow::selected(templates, open, id));
        let gone = current.is_some() && found.is_none();
        let belongs_words = match (current, found) {
            (None, _) => ANY_ENCOUNTER.to_owned(),
            (Some(_), Some(name)) => name,
            (Some(_), None) => MISSING_ENCOUNTER.to_owned(),
        };
        let own = current.is_some() && current == open.as_ref().map(|(id, _)| *id);
        let unread =
            splat::content::list_formats::unread_group_members(&draft.source, &draft.flags);
        let saved_members = draft.setup.members == draft.saved_setup.members;
        let side = draft.setup.side.clone();
        let members = snapshot.map_or_else(Vec::new, |snapshot| {
            let total = draft.setup.members.len();
            draft
                .setup
                .members
                .iter()
                .enumerate()
                .map(|(index, member)| {
                    member_row(
                        draft,
                        snapshot,
                        (at, index, total),
                        member,
                        &side,
                        &unread,
                        saved_members,
                        (self.expanded.as_deref(), sources),
                    )
                })
                .collect()
        });
        let count = draft
            .setup
            .members
            .iter()
            .map(|member| member.count)
            .sum::<u64>()
            + unread.iter().filter_map(|member| member.count).sum::<u64>();
        Some(GroupFields {
            id: draft.id(),
            side,
            belongs: current,
            belongs_words,
            belongs_help: match current {
                _ if own => None,
                None => Some("A run of any encounter offers this group."),
                Some(_) if gone => None,
                Some(_) => Some("Only runs of the selected encounter offer this group."),
            },
            belongs_fault: gone.then_some(GONE_ENCOUNTER),
            count: count as usize,
            heading: if draft.setup.members.is_empty() {
                String::new()
            } else {
                snapshot.map_or_else(String::new, |snapshot| members_heading(draft, snapshot))
            },
            members,
            unread_source: self
                .active
                .as_ref()
                .filter(|_| {
                    !unread.is_empty() && draft.origin() == design::save_row::DraftOrigin::Saved
                })
                .map(|campaign| (campaign.path.clone(), draft.path().to_owned())),
            unread: unread
                .iter()
                .map(|member| {
                    let (shown, base) =
                        unread_member_names(member, snapshot.map(|s| s.catalogue.as_ref()));
                    crate::encounters::RosterFault {
                        name: member_fault_name(&shown, Some(&base)),
                        line: member.flag.line,
                        problem: member
                            .flag
                            .words()
                            .unwrap_or_else(|| member.flag.message.clone()),
                        before: member.before,
                    }
                })
                .collect(),
            notes: NoteField::new(&draft.results_key, draft.id, &draft.path, &draft.notes),
        })
    }

    pub fn edit_notes<T>(
        &mut self,
        owner: Uuid,
        edit: impl FnOnce(&mut NoteBody) -> Option<T>,
    ) -> Option<T> {
        if let Some(draft) = &mut self.draft
            && draft.results_key.id() == owner
        {
            return edit(&mut draft.body);
        }
        let group = self
            .group_draft
            .iter_mut()
            .chain(self.draft.iter_mut().flat_map(|draft| &mut draft.groups))
            .find(|group| group.results_key() == owner)?;
        let answer = edit(&mut group.notes)?;
        group.touch();
        Some(answer)
    }

    pub fn check_note_link(
        &self,
        id: Uuid,
        base: splat_content_ui::note_editor::history::BodyRevision,
        link: &str,
    ) -> Result<(), crate::world::UnmakeError> {
        use crate::world::UnmakeError;
        let current = self
            .draft
            .as_ref()
            .filter(|draft| draft.id == id && draft.body.revision() == base)
            .map(|draft| (&draft.path, &draft.baseline, &draft.recovery))
            .or_else(|| {
                self.group_draft
                    .iter()
                    .chain(self.draft.iter().flat_map(|draft| &draft.groups))
                    .find(|group| group.id == id && group.notes.revision() == base)
                    .map(|group| (&group.path, &group.baseline, &group.recovery))
            });
        let Some(((path, baseline, recovery), active)) = current.zip(self.active.as_ref()) else {
            return Err(UnmakeError::Ended(
                "The draft changed. The linked file stays.".into(),
            ));
        };
        if recovery.change.is_some()
            || crate::encounters::disk::read(&active.path, path)
                .map_err(UnmakeError::Retry)?
                .as_ref()
                != baseline.as_ref()
        {
            return Err(UnmakeError::Ended(format!(
                "{path} changed on disk. The linked file stays."
            )));
        }
        if baseline.as_ref().is_some_and(|text| text.contains(link)) {
            return Err(UnmakeError::Ended(format!(
                "The link is saved in {path}. The linked file stays."
            )));
        }
        Ok(())
    }

    pub fn edit_group_at(&mut self, at: GroupAt, edit: impl FnOnce(&mut GroupEdit<'_>)) {
        if let Some(draft) = at.draft_mut(&mut self.group_draft, &mut self.draft) {
            edit(&mut GroupEdit(draft));
        }
    }

    pub fn member_act(&mut self, target: MemberTarget, act: MemberAct<'_>) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let Some((group, index)) = target.resolve_mut(&mut self.group_draft, &mut self.draft)
        else {
            return;
        };
        match act {
            MemberAct::Move(movement) => {
                let place =
                    crate::encounters::RowPlace::at(&group.setup.members, index, |row| &row.id.0);
                let Some(to) = movement.apply(&mut group.setup.members, index, |row, onto| {
                    MemberTarget::new(target.at, row) == *onto
                }) else {
                    return;
                };
                let member = &group.setup.members[to];
                let base = member_base(snapshot, &member.creature);
                group.member_new.push(MemberUndo::Moved {
                    name: shown_name(&member.overrides, base),
                    member: member.clone(),
                    place,
                });
                self.row_focus = Some(member_key(member));
            }
            MemberAct::Duplicate => {
                let mut member = group.setup.members[index].clone();
                let Some(entry) = entry_of(snapshot, &member.creature) else {
                    return;
                };
                if !snapshot
                    .creature_by_id(entry.id)
                    .is_some_and(|creature| creature.can_repeat())
                {
                    return;
                }
                member.id = Default::default();
                member.rejected = Default::default();
                self.row_focus = Some(member_key(&member));
                let name = shown_name(&member.overrides, entry.name.clone());
                group.member_new.push(MemberUndo::Added {
                    name,
                    member: member.clone(),
                    whole: true,
                });
                group.setup.members.insert(index + 1, member);
            }
            MemberAct::Remove => {
                if self.expanded.as_deref()
                    == Some(member_key(&group.setup.members[index]).as_str())
                {
                    self.expanded = None;
                }
                remove_member(group, index, snapshot);
            }
            MemberAct::Count(count) => {
                let member = &mut group.setup.members[index];
                if let Some(value) = member.rejected.edit("count", count) {
                    member.count = u64::try_from(value).unwrap_or(1).clamp(1, MAX_COUNT);
                }
            }
        }
        group.members_saved = None;
        group.touch();
    }

    pub fn toggle_member(&mut self, target: MemberTarget) {
        let Some((_, member)) = target.resolve(self) else {
            return;
        };
        let key = member_key(member);
        self.toggle_row(&key);
    }

    pub fn changes_form(&self, of: &ChangesOf) -> Option<ChangesForm> {
        let snapshot = self.snapshot.as_ref()?;
        match of {
            ChangesOf::Row(key) => {
                let draft = self.draft.as_ref()?;
                let slot = &draft.setup.roster[draft.slot_index(key)?];
                let entry = entry_of(snapshot, slot.creature.as_ref()?)?;
                let sides: Vec<String> = draft
                    .setup
                    .sides
                    .keys()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                Some(changes_form(
                    &row_key(draft.results_key.id(), &slot.key),
                    &slot.overrides,
                    entry,
                    &slot.side,
                    Some(&sides),
                ))
            }
            ChangesOf::Member(target) => {
                let (group, member) = target.resolve(self)?;
                let entry = entry_of(snapshot, &member.creature)?;
                Some(changes_form(
                    &member_key(member),
                    &member.overrides,
                    entry,
                    &group.setup.side,
                    None,
                ))
            }
        }
    }

    pub fn edit_changes(&mut self, of: &ChangesOf, edit: ChangeEdit) {
        if self.snapshot.is_none() {
            return;
        }
        match of {
            ChangesOf::Row(key) => {
                let Some(draft) = self.draft.as_mut() else {
                    return;
                };
                if let Some(index) = draft.slot_index(key) {
                    apply_change(&mut draft.setup.roster[index].overrides, edit);
                    draft.keep_sides();
                }
            }
            ChangesOf::Member(target) => {
                if let Some((group, index)) =
                    target.resolve_mut(&mut self.group_draft, &mut self.draft)
                    && apply_change(&mut group.setup.members[index].overrides, edit)
                {
                    group.touch();
                }
            }
        }
    }

    pub fn close_form(&mut self) {
        self.expanded = None;
    }

    pub fn replace_member(&mut self, target: MemberTarget, creature: Uuid) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let Some((group, index)) = target.resolve_mut(&mut self.group_draft, &mut self.draft)
        else {
            return;
        };
        let member = &mut group.setup.members[index];
        let reference = EntryRef::id(snapshot.stat_id(creature));
        let name = shown_name(&member.overrides, member_base(snapshot, &member.creature));
        let chosen = entry_of(snapshot, &reference)
            .map_or_else(|| reference.label(), |entry| entry.name.clone());
        let result = Replaced {
            member: member.id,
            before: std::mem::replace(&mut member.creature, reference.clone()),
            after: reference,
            words: format!("Replaced {name} with {chosen}."),
            name,
        };
        group.member_new.push(MemberUndo::Replaced(result));
        group.members_saved = None;
        group.touch();
        self.expanded = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn member_row(
    draft: &GroupDraft,
    snapshot: &Snapshot,
    (at, index, total): (GroupAt, usize, usize),
    member: &MemberDraft,
    side: &str,
    unread: &[splat::content::list_formats::UnreadGroupMember],
    saved_members: bool,
    (expanded, sources): (Option<&str>, Option<&crate::loot_editor::Sources>),
) -> MemberRow {
    let parsed = checked_changes(&member.overrides);
    let assessed = assess_member(
        snapshot,
        &member.creature,
        side,
        parsed.as_ref().map_err(String::as_str),
    );
    let entry = assessed.entry();
    let partial = match (&parsed, entry) {
        (Err(_), Some(_)) => split_unfinished(&member.overrides).ok(),
        _ => None,
    };
    let preview = partial.as_ref().map(|(values, _)| values);
    let overrides = entry.and(parsed.as_ref().ok().or(preview));
    let base = member_base(snapshot, &member.creature);
    let edit_name = if entry.is_none() {
        format!("Replace {base}")
    } else {
        format!("Changes for {base}")
    };
    let name = preview_name(overrides, base);
    let (detail, hp_missing) = match assessed.source {
        MemberSource::Found(entry, creature) => {
            let stats = preview.and_then(|values| values.resolve_for(entry, side).ok());
            let changed = assessed.changed.as_ref().ok().and_then(Option::as_ref);
            let (mut detail, hp_missing) =
                shown_detail(entry, creature, changed.or(stats.as_ref()));
            detail = super::super::roster_detail(&detail);
            if let Some(source) = &creature.source {
                detail.push_str(&format!(" · {source}"));
            }
            if member.overrides.contains_key("name") {
                detail.push_str(&format!(" · as {}", entry.name));
            }
            (detail, hp_missing)
        }
        MemberSource::Unavailable(..) => Default::default(),
    };
    let role = overrides
        .and_then(|values| values.side.as_deref())
        .unwrap_or(side);
    let parts = super::super::model::participant_facts(role, &detail, hp_missing);
    let key = member_key(member);
    let open = expanded == Some(key.as_str());
    let change_word = entry
        .zip(overrides)
        .filter(|_| !open && !member.overrides.is_empty())
        .map(|(entry, overrides)| {
            let missing = match (sources, overrides.loot.as_deref()) {
                (Some(sources), Some(loot)) => {
                    let parts = splat::content::loot::parts(loot);
                    sources.missing(parts.iter().map(String::as_str))
                }
                _ => Vec::new(),
            };
            change_words(overrides, entry, side, &missing)
        });
    let number = index
        + unread
            .iter()
            .filter(|unread| unread.before <= index)
            .count()
        + 1;
    let line = saved_members
        .then(|| draft.member_lines.get(index).copied())
        .flatten();
    let fault = match assessed.source {
        MemberSource::Unavailable(None, kind, cause) => {
            let changed = member
                .overrides
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|changed| !changed.is_empty());
            let deleted = missing_known(snapshot, &member.creature);
            Some(MemberProblem {
                words: member_fault(
                    changed.unwrap_or(&name),
                    (member.creature.link.is_some() || deleted).then_some(name.as_str()),
                    line,
                    cause,
                ),
                error: kind.tone() == Tone::Error,
                check_packages: !deleted,
            })
        }
        _ => None,
    };
    let change_fault = entry.and_then(|entry| {
        let error = assessed.changed.as_ref().err().filter(|_| !open)?;
        Some(member_fault(
            &name,
            Some(&entry.name),
            line,
            &override_error(error),
        ))
    });
    let change_rows = entry
        .zip(overrides)
        .filter(|_| change_fault.is_some())
        .map(|(entry, overrides)| {
            overrides
                .rows(&Base::of(entry, side))
                .iter()
                .map(|row| {
                    (
                        row.label.to_string(),
                        crate::encounter_run::change_preview(row),
                        row.by_hand,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    MemberRow {
        creature: entry.map(|entry| entry.id),
        target: MemberTarget::new(at, member),
        index,
        number,
        name,
        parts,
        count: member.count,
        rejected_count: member.rejected.get("count").map(str::to_owned),
        missing: entry.is_none(),
        first: index == 0,
        last: index + 1 == total,
        key,
        open,
        change_word,
        fault,
        change_fault,
        change_rows,
        edit_word: if entry.is_none() {
            "Replace…"
        } else {
            "Edit"
        },
        edit_name,
    }
}

pub struct GroupCard {
    pub index: usize,
    pub path: String,
    pub name: String,
    pub adding: bool,
    pub fields: GroupFields,
    pub focus: bool,
}

pub struct OwnedGroups {
    pub count: usize,
    pub cards: Vec<GroupCard>,
}

#[derive(Clone, Debug)]
pub enum OwnedAct {
    AddHere,
    Move(Option<Uuid>),
    Delete,
    Name(String),
}

impl Encounters {
    pub fn owned_groups(&mut self, ctx: &StateContext) -> Option<OwnedGroups> {
        let sources = crate::loot_editor::sources(ctx);
        let draft = self.draft.as_ref()?;
        if !draft.groups_read {
            return None;
        }
        let this = draft.id;
        let focus = self
            .draft
            .as_mut()
            .and_then(|draft| draft.focus_group.take());
        let draft = self.draft.as_ref()?;
        let (mut cards, moving): (Vec<_>, Vec<_>) = draft
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                Some(GroupCard {
                    index,
                    path: group.path.clone(),
                    name: group.name.clone(),
                    adding: draft.add_to.as_deref() == Some(group.path.as_str()),
                    fields: self.group_fields_at(GroupAt::Owned(index), sources.as_deref())?,
                    focus: focus.as_deref() == Some(group.path.as_str()),
                })
            })
            .partition(|card| card.fields.belongs == Some(this));
        let count = cards.len();
        cards.extend(moving);
        Some(OwnedGroups { count, cards })
    }

    pub fn guard_group_choices(&mut self, pending: impl Fn(&str) -> bool) {
        let Some(draft) = &mut self.draft else { return };
        draft.pending_move = None;
        for group in &mut draft.groups {
            let moving = !group.belongs_to(draft.id);
            if (moving || group.untouched_copy.is_some())
                && group
                    .setup
                    .members
                    .iter()
                    .any(|member| pending(&member_key(member)))
            {
                group.untouched_copy = None;
                if moving && draft.pending_move.is_none() {
                    draft.pending_move = Some(format!(
                        "Finish or clear the pending loot or effect in {} before moving the group.",
                        group.name
                    ));
                }
            }
        }
    }

    pub fn group_belongs_to(&mut self, at: GroupAt, encounter: Option<Uuid>) {
        match at {
            GroupAt::Open => {
                if let Some(group) = &mut self.group_draft {
                    group.set_owner(encounter.map(EntryRef::id));
                }
            }
            GroupAt::Owned(index) => self.owned_act(index, OwnedAct::Move(encounter)),
        }
    }

    pub fn owned_act(&mut self, index: usize, act: OwnedAct) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let Some(group) = draft.groups.get_mut(index) else {
            return;
        };
        let path = group.path.clone();
        match act {
            OwnedAct::AddHere => {
                if draft.add_to.as_deref() == Some(path.as_str()) {
                    draft.add_to = None;
                } else {
                    draft.add_to = Some(path);
                    self.focus_search = true;
                    self.editor_pane = EditorPane::Add;
                }
            }
            OwnedAct::Name(words) => {
                group.name = words;
                group.touch();
            }
            OwnedAct::Move(to) => {
                let owner = to.map(EntryRef::id);
                if group.setup.encounter == owner {
                    return;
                }
                let destination = match to {
                    None => "any encounter".to_owned(),
                    Some(id) => {
                        let templates = self.snapshot.as_ref().map(|s| &s.templates);
                        let open = Some((draft.id, draft.name.as_str()));
                        let Some(label) = BelongsRow::selected(templates, open, id) else {
                            return;
                        };
                        label
                    }
                };
                draft.new_results.push(super::super::DraftUndo::MovedGroup {
                    key: group.results_key(),
                    watch: group.results_watch(),
                    name: group.name(),
                    from: group.setup.encounter.clone(),
                    destination,
                });
                group.set_owner(owner);
                draft.add_to.take_if(|target| *target == path);
            }
            OwnedAct::Delete => {
                draft.add_to.take_if(|target| *target == path);
                let removed = draft.groups.remove(index);
                draft
                    .new_results
                    .push(super::super::DraftUndo::RemovedGroup {
                        index,
                        group: Box::new(removed.clone()),
                    });
                draft.deleted_groups.push(removed);
            }
        }
    }

    pub fn new_owned_group(&mut self) {
        self.start_owned_group(None);
    }

    pub(in crate::encounters) fn start_owned_group(&mut self, source: Option<&RunGroup>) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let mut group = GroupDraft::for_encounter(draft.id);
        group.name = free_name(
            source.map_or(&group.name, |source| &source.name),
            draft.groups.iter().map(GroupDraft::title),
        );
        if let Some(source) = source {
            group.notes.loaded(&source.notes);
            group.setup.side.clone_from(&source.side);
            group.setup.sides.clone_from(&source.sides);
            group.setup.members = source
                .members
                .iter()
                .map(|member| MemberDraft {
                    id: MemberId::default(),
                    rejected: Default::default(),
                    creature: EntryRef::id(member.entry.id),
                    count: member.count,
                    overrides: member.overrides.to_mapping(),
                    extra: Mapping::new(),
                })
                .collect();
            draft
                .new_results
                .push(super::super::DraftUndo::CopiedGroup {
                    key: group.results_key(),
                    name: group.name(),
                    untouched: Arc::downgrade(group.untouched_copy.insert(Arc::new(()))),
                });
        }
        self.editor_pane = EditorPane::Roster;
        draft.add_to = source.is_none().then(|| group.path.clone());
        draft.focus_group = Some(group.path.clone());
        draft.groups.push(group);
    }
}
