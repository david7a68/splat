//! The groups of a campaign as fights and session plans offer them, and what a plan opens here.

use super::*;
use crate::design::resolved::Resolved as Found;
use crate::difficulty::creature_xp;
use crate::encounter_run::{GroupMember, MemberFault};
use crate::file_batch::Print;
use splat::content::list_formats;
use splat_session_records::encounters::PlanNames;

#[derive(Default)]
pub(super) struct GroupList {
    by_id: HashMap<Uuid, (usize, Option<Print>)>,
    rows: Arc<Vec<Arc<RunGroup>>>,
    for_any: Vec<usize>,
    by_encounter: HashMap<Uuid, Vec<usize>>,
    orphans: Vec<usize>,
}

impl GroupList {
    pub fn new(rows: Vec<Arc<RunGroup>>, catalogue: &Catalogue) -> Self {
        let mut list = Self::default();
        for (at, group) in rows.iter().enumerate() {
            let print = catalogue.text_of(group.id);
            let print = print.map(|text| Print::of(text.as_bytes()));
            list.by_id.insert(group.id, (at, print));
            match group.encounter {
                None => list.for_any.push(at),
                Some(encounter) => {
                    list.by_encounter.entry(encounter).or_default().push(at);
                    if group.encounter_name.is_none() {
                        list.orphans.push(at);
                    }
                }
            }
        }
        list.rows = Arc::new(rows);
        list
    }

    pub fn by_id(&self, id: Uuid) -> Option<&Arc<RunGroup>> {
        self.rows.get(self.by_id.get(&id)?.0)
    }

    pub fn print(&self, id: Uuid) -> Option<Print> {
        self.by_id.get(&id)?.1
    }

    pub fn shared(&self) -> &Arc<Vec<Arc<RunGroup>>> {
        &self.rows
    }

    pub fn for_any(&self) -> impl Iterator<Item = &Arc<RunGroup>> {
        self.for_any.iter().map(|&at| &self.rows[at])
    }

    pub fn for_encounter(&self, id: Uuid) -> impl Iterator<Item = &Arc<RunGroup>> {
        let places = self.by_encounter.get(&id);
        places.into_iter().flatten().map(|&at| &self.rows[at])
    }

    pub fn orphans(&self) -> impl Iterator<Item = &Arc<RunGroup>> {
        self.orphans.iter().map(|&at| &self.rows[at])
    }
}

/// A plan offers a group for any encounter, and each file of an id that several files claim.
pub(super) fn plan_offer(
    groups: &[Arc<RunGroup>],
    claimed: Vec<Arc<RunGroup>>,
) -> Vec<Arc<RunGroup>> {
    let mut files: Vec<Vec<Arc<RunGroup>>> = Vec::new();
    let mut at = HashMap::new();
    for group in groups.iter().cloned().chain(claimed) {
        let place = *at.entry(group.id).or_insert(files.len());
        if place == files.len() {
            files.push(Vec::new());
        }
        files[place].push(group);
    }
    let offered = files
        .into_iter()
        .map(|files| match Found::from_matches(files) {
            Found::One(group) if group.encounter.is_none() => vec![group],
            Found::One(_) | Found::None => Vec::new(),
            Found::Many(files) => files,
        });
    offered.flatten().collect()
}

pub(super) fn claimed_groups(catalogue: &Catalogue, campaign: Uuid) -> Vec<Arc<RunGroup>> {
    let claimed = catalogue.claimed(&["encounter_group"]);
    claimed
        .filter(|e| e.owner == campaign)
        .map(|e| {
            let entry = &e.entry;
            let note = catalogue.unreadable.get(&entry.id);
            let problem = note.map(|note| note.word.clone());
            let owner = content::encounter_group::EncounterGroup::of(entry).ok();
            Arc::new(RunGroup {
                encounter: owner.and_then(|group| group.encounter),
                problem: Some(problem.unwrap_or_else(|| "Two files claim this group.".into())),
                ..RunGroup::empty(entry.id, entry.path.clone(), entry.name.clone())
            })
        })
        .collect()
}

pub(super) fn group_list(snapshot: &Snapshot, campaign: Uuid) -> Vec<Arc<RunGroup>> {
    let entries = snapshot.catalogue.entries.values();
    let own =
        entries.filter(|e| e.private && e.owner == campaign && e.entry.kind == "encounter_group");
    let mut groups: Vec<_> = own
        .filter_map(|e| resolve_group(&e.entry, snapshot, campaign))
        .collect();
    groups.sort_by_key(|group| group.name.to_lowercase());
    groups
}

/// The group as a fight takes it: the members that can join, and why the others cannot.
fn resolve_group(entry: &Entry, snapshot: &Snapshot, campaign: Uuid) -> Option<Arc<RunGroup>> {
    let catalogue = &snapshot.catalogue;
    let setup = serde_yaml_ng::from_value::<GroupSetup>(entry.fields.get(Team::FIELD)?.clone());
    let setup = setup.ok()?;
    let body = format!("{}{}", "\n".repeat(entry.body_line - 1), entry.body);
    let unread = list_formats::unread_group_members(&body, &entry.flags);
    if let Err(error) = content::encounter_group::EncounterGroup::of(entry)
        && (unread.is_empty()
            || error != "This group is empty. Add at least one creature."
            || !setup.members.is_empty()
            || !setup.extra.is_empty())
    {
        return None;
    }
    let text = catalogue.text_of(entry.id);
    let lines = text.map_or_else(Vec::new, |text| {
        list_formats::group_member_lines(&text, &entry.flags)
    });
    let side = setup.team.side.trim().to_owned();
    let mut group = RunGroup::empty(entry.id, entry.path.clone(), entry.name.clone());
    for (index, member) in setup.members.into_iter().enumerate() {
        let row = member.row();
        let count = row.number();
        let values = Overrides::parse(&row.overrides);
        let changes = values.as_ref().map_err(String::as_str);
        let reference = row.creature.as_ref()?;
        let resolved = row.entry(catalogue);
        match member_problem(snapshot, reference, &side, changes) {
            Ok(()) => {
                let (creature, overrides) = (resolved?, values.unwrap_or_default());
                match creature_xp(creature) {
                    Some(each) => group.xp = group.xp.saturating_add(each.saturating_mul(count)),
                    None => group.xp_unknown.push(creature.name.clone()),
                }
                group.members.push(GroupMember {
                    entry: Arc::new(snapshot.run_entry(creature.id, overrides.name.as_deref())),
                    count,
                    overrides,
                });
            }
            Err((kind, cause)) => {
                let base = match resolved {
                    Some(entry) => Some(entry.name.clone()),
                    None => reference.link.as_deref().and_then(doc::link_name),
                };
                let shown = changed_name(&row.overrides).map(|name| name.trim().to_owned());
                let shown = shown.or_else(|| base.clone());
                let shown = shown.unwrap_or_else(|| "Unknown creature".into());
                let name = match resolved {
                    Some(_) => shown_as(&shown, base.as_deref()),
                    None => shown.clone(),
                };
                let line = lines.get(index).copied();
                let words = member_fault(&shown, base.as_deref(), line, &cause);
                group.warnings.push(MemberFault::new(kind, words));
                group.unavailable_members.push((index, count, name));
                group.unavailable = group.unavailable.saturating_add(count);
            }
        }
    }
    for member in unread {
        let shown = unread_member_name(&member, catalogue);
        let flag = &member.flag;
        let words = match flag.cause() {
            Some(cause) => member_fault(&shown, None, Some(flag.line), cause),
            None => member_fault(&shown, None, None, &flag.message),
        };
        group
            .warnings
            .push(MemberFault::new(FaultKind::Unreadable, words));
        let count = member.count.unwrap_or(1);
        group.unavailable = group.unavailable.saturating_add(count);
        let name = format!("{shown} (not read)");
        group.unavailable_members.push((member.before, count, name));
    }
    let faults: Vec<_> = group
        .warnings
        .iter()
        .map(|fault| fault.text.as_str())
        .collect();
    group.problem = group.members.is_empty().then(|| match faults[..] {
        [] => "No members can join.".into(),
        _ => faults.join("\n"),
    });
    let encounter = setup.team.encounter.and_then(|reference| reference.id);
    let owner = encounter.and_then(|id| catalogue.entries.get(&id));
    let owner = owner.filter(|owner| {
        owner.private && owner.owner == campaign && owner.entry.kind == "encounter"
    });
    Some(Arc::new(RunGroup {
        side,
        sides: setup.team.sides,
        encounter,
        encounter_name: owner.map(|owner| owner.entry.name.clone()),
        notes: list_formats::prose(entry),
        ..group
    }))
}

#[derive(Clone, Default)]
pub struct PlanKept {
    pub fights: Arc<[PlanFight]>,
    pub groups: Arc<[Arc<RunGroup>]>,
    pub fight_of_run: Arc<HashMap<Uuid, usize>>,
    pub names: Arc<PlanNames>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanOpen {
    Opened,
    Refused(&'static str),
    Failed,
}

const GONE: &str = "This encounter is no longer in the campaign. Open it from Encounters.";

impl Encounters {
    pub fn plan_fights_revision(&mut self) -> Revision {
        self.plan_read.set(self.plan_revision());
        self.plan_read.revision()
    }

    pub fn plan_revision(&self) -> Option<Revision> {
        self.snapshot.as_ref().map(|snapshot| snapshot.revision)
    }

    pub fn plan_kept(&mut self) -> PlanKept {
        let revision = (self.plan_fights_revision(), self.saved_runs_revision());
        if let Some(kept) = self.plan_kept.get(revision) {
            return kept.clone();
        }
        let fights = self.plan_fights();
        let groups = self.plan_groups();
        let fight = |fight: &'_ PlanFight| (fight.name.clone(), fight.path.clone(), fight.id);
        let of_fights: Vec<_> = fights.iter().map(fight).collect();
        let names = PlanNames::new(
            of_fights
                .iter()
                .map(|(name, path, id)| (&**name, &**path, *id)),
            groups
                .iter()
                .map(|group| (&*group.name, &*group.path, group.id)),
        );
        let built = PlanKept {
            fight_of_run: splat_session_records::encounters::fight_of_run(&fights).into(),
            fights: fights.into(),
            groups: groups.into(),
            names: names.into(),
        };
        self.plan_kept.get_or(revision, || built).clone()
    }

    pub fn plan_fights(&self) -> Vec<PlanFight> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let runs = self.saved_runs();
        let ready = snapshot.templates.iter().map(|template| {
            let summary = template.summary.as_ref();
            PlanFight {
                saved: runs.unfinished_of(template.id).cloned(),
                id: template.id,
                name: template.name.clone(),
                path: template.path.clone(),
                summary: summary
                    .map(|roster| roster.parts.clone())
                    .unwrap_or_default(),
                revision: summary.map(|roster| roster.revision),
                difficulty: template.difficulty.clone(),
            }
        });
        let claimed = snapshot.catalogue.claimed(&["encounter"]).map(|copy| {
            let entry = &copy.entry;
            PlanFight::unprepared(entry.id, entry.name.clone(), entry.path.clone())
        });
        ready.chain(claimed).collect()
    }

    pub fn plan_groups(&self) -> Vec<Arc<RunGroup>> {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or_else(Vec::new, |snapshot| snapshot.plan_groups.clone())
    }

    /// Why nothing can open here now: a draft with changes is open.
    pub fn plan_group_blocked(&self) -> Option<&'static str> {
        let held = design::first_unsaved(self).map(design::Unsaved::reason);
        held.or(self.snapshot.is_none().then_some(STILL_READING))
    }

    pub fn plan_blocked(&self) -> Option<&'static str> {
        let reading = self.reading.busy().then_some(STILL_READING);
        self.start_blocked().or(reading)
    }

    pub fn plan_group_id(&self, path: &str) -> Option<Uuid> {
        let groups = self.snapshot.as_ref()?.groups.shared();
        groups
            .iter()
            .find(|group| group.path == path)
            .map(|group| group.id)
    }

    /// Whether the refusal to open `group` in the plan still is true.
    pub fn plan_refusal_stands(&self, group: Uuid) -> bool {
        self.plan_group_blocked().is_some() && self.group_name(group).is_some()
    }

    fn held(&mut self) -> Option<&'static str> {
        let reason = design::first_unsaved(self)?.reason();
        self.fail(reason);
        Some(reason)
    }

    pub fn new_group_in_plan(&mut self) -> PlanOpen {
        if let Some(reason) = self.held() {
            return PlanOpen::Refused(reason);
        }
        self.begin_group("");
        self.group_in_plan = true;
        PlanOpen::Opened
    }

    pub fn new_group_from_run(&mut self, name: &str) {
        if self.held().is_none() {
            self.begin_group(name);
        }
    }

    pub fn new_group(&mut self) {
        self.new_group_from_run("");
    }

    fn begin_group(&mut self, name: &str) {
        let base = if name.trim().is_empty() {
            "New group"
        } else {
            name
        };
        let id = Uuid::nil();
        let name = matching_name(base, |name| {
            let taken =
                |s: &Snapshot| s.group_names.taken(name, id) || s.encounter_names.taken(name, id);
            self.snapshot.as_ref().is_some_and(taken)
        });
        self.show(None, Some(Doc::new_group(&name, None)));
        self.focus_name = true;
    }

    /// Put these editors on screen in place of what was open.
    pub(super) fn show(&mut self, draft: Option<Encounter>, group: Option<Doc<Team>>) {
        let empty = group.as_ref().is_some_and(|group| group.rows.is_empty());
        self.pane = [NarrowPane::Roster, NarrowPane::Add][usize::from(empty)];
        self.draft = draft;
        self.group = group;
        self.creature = None;
        self.group_in_plan = false;
        self.from_session = None;
        self.plan_on_save = false;
        self.expanded = None;
        self.search.clear();
        self.row_acts.clear();
        self.acts.changed(SAVED);
        self.take_refusal();
    }

    pub fn open_group_in_plan(&mut self, path: &str, active: &Campaign) -> PlanOpen {
        if let Some(reason) = self.held() {
            return PlanOpen::Refused(reason);
        }
        if !self.open_group_file(path, active, None) {
            return PlanOpen::Failed;
        }
        self.group_in_plan = true;
        PlanOpen::Opened
    }

    pub fn group_open_in_plan(&self) -> bool {
        self.group_in_plan && self.group.is_some()
    }

    /// The discarded group of the plan can come back.
    pub fn group_discard_in_plan(&self) -> Option<&design::acts::Act<Self>> {
        let open = self.group_in_plan && self.group.is_none();
        let mut acts = self.acts.newest_first().filter(|_| open);
        acts.find(|act| act.object.starts_with(GROUP_DRAFT))
    }

    pub fn new_from_plan(&mut self, session: Option<Uuid>) -> PlanOpen {
        if let Some(reason) = self.held() {
            return PlanOpen::Refused(reason);
        }
        self.new_encounter();
        self.from_session = session;
        self.plan_on_save = true;
        PlanOpen::Opened
    }

    pub fn new_encounter(&mut self) {
        if self.held().is_some() {
            return;
        }
        let mut draft = Encounter::new();
        if let Some(snapshot) = &self.snapshot {
            let party = snapshot.creatures.iter().filter(|c| c.party);
            draft.rows.extend(party.map(|c| Row::slot(c.id, "party")));
        }
        self.show(Some(draft), None);
        self.focus_name = true;
    }

    pub fn edit_from_plan(
        &mut self,
        id: Uuid,
        session: Option<Uuid>,
        active: &Campaign,
    ) -> Result<(), String> {
        if let Some(reason) = self.plan_group_blocked() {
            return Err(reason.to_owned());
        }
        let row = self.snapshot.as_ref();
        let row = row.and_then(|snapshot| snapshot.templates.first_with_id(id));
        let path = row.map(|row| row.path.clone());
        let path = path.filter(|path| active.path.join(path).is_file());
        let draft = Encounter::open(&active.path, &path.ok_or(GONE)?)?;
        if draft.id != id {
            return Err(GONE.to_owned());
        }
        self.show(Some(draft), None);
        self.from_session = session;
        Ok(())
    }

    pub fn open_group_id(&self) -> Option<Uuid> {
        let open = self.group.as_ref().filter(|_| !self.group_in_plan);
        open.filter(|group| group.baseline.is_some())
            .map(|group| group.id)
    }

    pub fn group_name(&self, id: Uuid) -> Option<&str> {
        Some(&self.snapshot.as_ref()?.groups.by_id(id)?.name)
    }

    pub fn return_to_group(&mut self, id: Uuid, active: &Campaign) -> bool {
        if self.held().is_some() {
            return false;
        }
        let snapshot = self.snapshot.as_ref();
        let path = snapshot.and_then(|snapshot| Some(snapshot.groups.by_id(id)?.path.clone()));
        path.is_some_and(|path| self.open_group_file(&path, active, Some(id)))
    }

    pub(super) fn open_group_file(
        &mut self,
        path: &str,
        active: &Campaign,
        expected: Option<Uuid>,
    ) -> bool {
        let read = Doc::open_group(&active.path, path, self.snapshot.as_ref());
        match read {
            Ok(group) if expected.is_none_or(|id| group.id == id) => {
                self.show(None, Some(group));
                return true;
            }
            Ok(_) => self.fail("The group file changed. Open it from Groups."),
            Err(error) => self.fail(error),
        }
        false
    }

    pub fn open_encounter(&self) -> Option<Uuid> {
        let draft = self.draft.as_ref()?;
        draft.baseline.as_ref().map(|_| draft.id)
    }

    pub fn encounter_name(&self, id: Uuid) -> Option<&str> {
        Some(&self.snapshot.as_ref()?.templates.first_with_id(id)?.name)
    }

    pub fn encounter_source(&self, id: Uuid) -> Option<&str> {
        let row = self.snapshot.as_ref()?.templates.first_with_id(id)?;
        Some(design::layout::picker_folder(&row.path, &row.name).unwrap_or(&row.path))
    }

    pub fn has_encounter(&self, id: Uuid) -> bool {
        self.snapshot.is_none() || self.encounter_name(id).is_some()
    }

    pub fn return_to(&mut self, id: Option<Uuid>, active: &Campaign) -> bool {
        let open = self.draft.is_some() || self.group.is_some();
        if self.group.is_none() && self.open_encounter() == id && (id.is_some() || !open) {
            return true;
        }
        if self.held().is_some() {
            return false;
        }
        let Some(id) = id else {
            self.show(None, None);
            return true;
        };
        match self.edit_from_plan(id, None, active) {
            Ok(()) => true,
            Err(reason) => {
                self.fail(reason);
                false
            }
        }
    }

    pub fn end_session_route(&mut self) {
        self.from_session = None;
    }

    /// The name of an encounter, with its folder when another one has the same name.
    pub fn encounter_label(&self, id: Uuid) -> Option<String> {
        let templates = &self.snapshot.as_ref()?.templates;
        let row = templates.first_with_id(id);
        if let Some(draft) = self.draft.as_ref().filter(|draft| draft.id == id) {
            let same = usize::from(row.is_some_and(|row| row.name == draft.name));
            return Some(match row {
                _ if templates.named_count(&draft.name) <= same => draft.name.clone(),
                Some(row) => label_with_file(&draft.name, &row.path),
                None => format!("{} · Not saved yet", draft.name),
            });
        }
        let row = row?;
        let alone = templates.named_count(&row.name) < 2
            && self
                .draft
                .as_ref()
                .is_none_or(|draft| draft.name != row.name);
        Some(if alone {
            row.name.clone()
        } else {
            label_with_file(&row.name, &row.path)
        })
    }

    /// The encounters that a group can belong to, the open one last.
    pub fn owner_choices(&self, words: &str) -> Vec<(Uuid, String)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let words = words.trim().to_lowercase();
        let held = snapshot.templates.holding(&words);
        let places = (0..held.len()).filter_map(|row| held.at(row));
        let open = self.draft.as_ref();
        let own = open.filter(|draft| draft.name.to_lowercase().contains(&words));
        let ids = places
            .map(|place| snapshot.templates[place].id)
            .filter(|id| open.is_none_or(|draft| draft.id != *id))
            .chain(own.map(|draft| draft.id));
        ids.filter_map(|id| Some((id, self.encounter_label(id)?)))
            .collect()
    }
}

pub(super) fn label_with_file(name: &str, path: &str) -> String {
    let extra = design::layout::picker_folder(path, name).unwrap_or(path);
    format!("{name} · {extra}")
}
