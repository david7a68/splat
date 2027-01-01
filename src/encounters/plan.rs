//! The groups of a campaign as fights and session plans offer them, and what a plan opens here.

use super::*;
use crate::design::resolved::Resolved as Found;
use crate::encounter_run::{GroupMember, MemberFault};
use crate::file_batch::Print;
use splat::content::list_formats;
use splat_content::matching::{
    NameList, Shown,
    choices::{self, ChoiceList},
};
use splat_session_records::encounters::{DraftFight, FileChoices, Held, PlanNames};

#[derive(Default)]
pub(super) struct GroupList {
    by_id: HashMap<Uuid, (usize, Option<Print>)>,
    rows: Arc<Vec<Arc<RunGroup>>>,
    /// By the encounter that they belong to; `None` holds those for any encounter.
    by_owner: HashMap<Option<Uuid>, Vec<usize>>,
    shared_names: NameList,
}

impl GroupList {
    pub fn new(rows: Vec<Arc<RunGroup>>, catalogue: &Catalogue) -> Arc<Self> {
        let mut list = Self::default();
        for (at, group) in rows.iter().enumerate() {
            let print = catalogue.text_of(group.id);
            let print = print.map(|text| Print::of(text.as_bytes()));
            list.by_id.insert(group.id, (at, print));
            list.by_owner.entry(group.encounter).or_default().push(at);
        }
        list.rows = Arc::new(rows);
        let names = NameList::new(list.of(None).map(|group| group.name.as_str()));
        list.shared_names = names;
        Arc::new(list)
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

    pub fn of(&self, encounter: Option<Uuid>) -> impl Iterator<Item = &Arc<RunGroup>> {
        let places = self.by_owner.get(&encounter);
        places.into_iter().flatten().map(|&at| &self.rows[at])
    }
}

/// Positions in the shared groups of the same read that supplied the names.
#[derive(Default)]
pub struct FoundGroups {
    groups: Arc<GroupList>,
    shown: Shown,
}

impl FoundGroups {
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn get(&self, row: usize) -> Option<&Arc<RunGroup>> {
        let place = self.shown.at(row)?;
        self.groups
            .rows
            .get(*self.groups.by_owner.get(&None)?.get(place)?)
    }

    pub fn position(&self, id: Uuid) -> Option<usize> {
        let (at, _) = self.groups.by_id.get(&id)?;
        let place = self.groups.by_owner.get(&None)?.binary_search(at).ok()?;
        self.shown.row_of(place)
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
                group.members.push(GroupMember {
                    file: row.file(snapshot).map(str::to_owned),
                    entry: Arc::new(snapshot.run_entry(
                        creature.id,
                        overrides.name.as_deref(),
                        row.npc_id(),
                    )),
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
                let line = lines.get(index).copied();
                let words = member_fault(&shown, base.as_deref(), line, &cause);
                group.warnings.push(MemberFault::new(kind, words));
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
    }
    let duplicate = Npcs::group().add_group(&group).err();
    if group.members.is_empty() || duplicate.is_some() {
        let mut faults: Vec<_> = group
            .warnings
            .iter()
            .map(|fault| fault.text.as_str())
            .collect();
        faults.extend(duplicate.as_deref());
        group.problem = Some(match faults[..] {
            [] => "No members can join.".into(),
            _ => faults.join("\n"),
        });
    }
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

/// Both pickers share the same files, but only Add to encounter offers a new waiting draft.
#[derive(Clone, PartialEq)]
pub struct OwnerRevision {
    files: Option<Revision>,
    open: Option<(Uuid, String)>,
    drafts: Revision,
    unsaved: bool,
}

pub(super) type OwnerCache = std::cell::RefCell<Kept<OwnerRevision, Arc<OwnerIndex>>>;

/// The open encounter and the drafts whose names no longer match their files
/// follow the files. An unchanged draft keeps its saved place.
#[derive(Default)]
pub(super) struct OwnerIndex {
    files: FileChoices,
    drafts: ChoiceList<Uuid>,
    labels: Vec<(Uuid, String)>,
}

pub struct OwnerChoices {
    index: Arc<OwnerIndex>,
    files: Held,
    drafts: choices::Found,
}

impl OwnerChoices {
    pub fn len(&self) -> usize {
        self.files.len() + self.drafts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.drafts.is_empty()
    }

    pub fn get(&self, page: &Encounters, row: usize) -> Option<(Uuid, String)> {
        if let Some(row) = row.checked_sub(self.files.len()) {
            return self.index.labels.get(self.drafts.place(row)?).cloned();
        }
        let id = self.files.id(row)?;
        Some((id, page.encounter_label(id)?))
    }

    pub fn position(&self, id: Uuid) -> Option<usize> {
        self.files
            .position(id)
            .or_else(|| Some(self.files.len() + self.index.drafts.position(&self.drafts, &id)?))
    }

    pub fn starting(&self, words: &str) -> Option<usize> {
        self.files
            .starting(words)
            .or_else(|| Some(self.files.len() + self.index.drafts.starting(&self.drafts, words)?))
    }
}

use super::open::Destination;

impl Encounters {
    pub fn find_groups(&self, words: &str) -> FoundGroups {
        let Some(snapshot) = &self.snapshot else {
            return FoundGroups::default();
        };
        let groups = &snapshot.groups;
        FoundGroups {
            groups: Arc::clone(groups),
            shown: groups.shared_names.holding(&words.trim().to_lowercase()),
        }
    }

    pub fn plan_fights_revision(&mut self) -> Revision {
        let unread = self.plan_group_blocked().map(str::to_owned);
        self.plan_read.set((self.plan_revision(), unread));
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
        let snapshot = self.snapshot.as_ref();
        let groups = snapshot.map_or_else(Vec::new, |snapshot| snapshot.plan_groups.clone());
        let names = PlanNames::new(
            fights
                .iter()
                .map(|fight| (&*fight.name, &*fight.path, fight.id)),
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

    /// The plan that the open encounter can join: the nearest one, while its saved note is in none.
    /// Before the first save it has the words and no act.
    pub fn plan_offer(&mut self, story: &Story<'_>) -> Option<(String, Option<ForPlan>)> {
        let (near, draft) = (story.next.first()?, self.open.draft.as_ref()?);
        let id = draft.id;
        if draft.baseline.is_none() {
            return (!self.open.plan_on_save).then(|| (plan_in(near), None));
        }
        let names = self.plan_kept().names;
        let file = self.snapshot.as_ref()?.templates.first_with_id(id)?;
        let (name, path) = (&file.name, &file.path);
        let (planned, _) = story.planned.links_of(id, name, path, &names);
        let plan = ForPlan {
            encounter: id,
            path: path.clone(),
            name: name.clone(),
            session: near.id,
        };
        planned.is_none().then(|| (plan_in(near), Some(plan)))
    }

    /// Read the editor of just this row. A draft changes neither the index nor the plan links.
    pub fn draft_fight(&self, id: Uuid) -> Option<DraftFight> {
        let open = self
            .waiting
            .get(&id)
            .or_else(|| (self.open.id() == Some(id) && self.open.kept()).then_some(&self.open))?;
        let draft = open.draft.as_ref()?;
        let snapshot = self.snapshot.as_ref()?;
        let (_, summary) = snapshot.roster(&draft.rows, &draft.more);
        Some(DraftFight {
            name: shown_name(&draft.name).into(),
            summary,
            difficulty: snapshot.difficulty(&draft.rows, &draft.more.sides, None),
        })
    }

    /// What a DM needs to recognise a draft in a list or picker.
    pub fn draft_summary(&self, id: Uuid) -> Option<String> {
        let fight = self.draft_fight(id)?;
        let mut roster = fight.summary.ledger_text();
        if roster.is_empty() {
            roster = "No participants yet".into();
        }
        Some(design::joined([
            roster,
            fight.difficulty.form().unwrap_or_default(),
            fight
                .difficulty
                .rating
                .as_ref()
                .and_then(Rating::room)
                .unwrap_or_default(),
        ]))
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
        let claimed = snapshot
            .claimed_fights()
            .map(|entry| PlanFight::unprepared(entry.id, entry.name.clone(), entry.path.clone()));
        ready.chain(claimed).collect()
    }

    pub fn plan_group_blocked(&self) -> Option<&str> {
        self.snapshot.is_none().then(|| self.reading.why_not())
    }

    pub fn plan_blocked(&self) -> Option<&'static str> {
        let reading = self.reading.busy().then_some(STILL_READING);
        self.start_blocked().or(reading)
    }

    /// The first save puts the group in the plan of `session`. A group with a name goes on with its
    /// creatures.
    pub fn new_group_from_plan(&mut self, name: &str, session: Option<Uuid>) {
        self.new_group_from_run(name);
        self.for_plan(session);
        if !name.trim().is_empty() {
            self.open.focus = Some(EditorFocus::Search);
        }
    }

    fn for_plan(&mut self, session: Option<Uuid>) {
        self.open.from_session = session;
        self.open.plan_on_save = true;
    }

    pub fn new_group_from_run(&mut self, name: &str) {
        let name = self.next_group_name(name);
        self.create(Doc::new_group(&name, None).into(), Destination::Page);
    }

    pub fn new_group(&mut self) {
        self.new_group_from_run("");
    }

    pub fn next_group_name(&self, name: &str) -> String {
        let base = if name.trim().is_empty() {
            "New group"
        } else {
            name
        };
        matching_name(base, |name| self.name_taken(name))
    }

    pub fn has_fight_name(&self, name: &str) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| s.encounter_names.taken(name, Uuid::nil()))
    }

    fn name_taken(&self, name: &str) -> bool {
        self.has_fight_name(name)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.group_names.taken(name, Uuid::nil()))
    }

    pub fn check_new_name(&self, name: &str) -> Result<(), String> {
        if self.name_taken(name) {
            return Err(format!(
                "An encounter or a group is named {name}. Type another name."
            ));
        }
        Ok(())
    }

    pub fn new_from_plan(&mut self, session: Option<Uuid>) {
        self.new_encounter();
        self.for_plan(session);
    }

    pub fn new_encounter(&mut self) {
        let snapshot = self.snapshot.as_ref();
        let draft = snapshot.map_or_else(Encounter::new, Encounter::for_party);
        self.create(draft.into(), Destination::Page);
    }

    pub fn edit_from_plan(&mut self, id: Uuid, session: Option<Uuid>) -> Result<(), String> {
        self.visit(id, Destination::FromSession(session), None)?;
        self.ask_search();
        Ok(())
    }

    pub fn open_group_id(&self) -> Option<Uuid> {
        self.open.group.as_ref().map(|group| group.id)
    }

    pub fn group_name(&self, id: Uuid) -> Option<&str> {
        let open = self.editor(id).and_then(|open| open.group.as_ref());
        open.map(|g| g.name.as_str())
            .or_else(|| Some(&self.snapshot.as_ref()?.groups.by_id(id)?.name))
    }

    pub fn group_label(&self, group: &RunGroup) -> String {
        self.draft_label(group.id, &group.name, true, Some(&group.path))
    }

    pub fn open_encounter(&self) -> Option<Uuid> {
        self.open.draft.as_ref().map(|draft| draft.id)
    }

    pub fn encounter_name(&self, id: Uuid) -> Option<&str> {
        let open = self.editor(id).and_then(|open| open.draft.as_ref());
        open.map(|d| d.name.as_str())
            .or_else(|| Some(&self.snapshot.as_ref()?.templates.first_with_id(id)?.name))
    }

    pub fn encounter_source(&self, id: Uuid) -> Option<&str> {
        let row = self.snapshot.as_ref()?.templates.first_with_id(id)?;
        Some(design::layout::picker_folder(&row.path, &row.name).unwrap_or(&row.path))
    }

    pub fn return_to(&mut self, id: Option<Uuid>) -> bool {
        let Some(id) = id else {
            self.leave_for_list();
            return true;
        };
        match self.visit(id, Destination::Page, None) {
            Ok(()) => true,
            Err(reason) => {
                self.fail(reason);
                false
            }
        }
    }

    /// The DM left the editor. A new note for a plan still goes there with its first save.
    pub fn end_session_route(&mut self) {
        self.open.retry = None;
        if !self.open.plan_on_save {
            self.open.from_session = None;
        }
    }

    /// A group can belong to the open encounter or a file that is still present.
    pub fn encounter_label(&self, id: Uuid) -> Option<String> {
        #[cfg(any(test, feature = "test-support"))]
        content::work::entry_work(content::work::EntryWork::SearchRow);
        Some(self.encounter_with_rules(id)?.0)
    }

    /// The owner's name and rules come from the same version of the encounter.
    fn encounter_with_rules(&self, id: Uuid) -> Option<(String, Option<&Mapping>)> {
        if let Some(editor) = self.editor(id) {
            if self.open_encounter() != Some(id) {
                self.snapshot.as_ref()?.templates.first_with_id(id)?;
            }
            let sides = &editor.draft.as_ref()?.more.sides;
            return Some((self.editor_label(editor)?, Some(sides)));
        }
        let snapshot = self.snapshot.as_ref()?;
        let row = snapshot.templates.first_with_id(id)?;
        let label = self.draft_label(id, &row.name, false, Some(&row.path));
        let sides = snapshot
            .previews
            .get(&row.path)
            .map(|preview| &preview.sides);
        Some((label, sides))
    }

    /// Outside the encounter editor, say when the rule and XP come from its draft.
    pub(super) fn group_rules(&self, owner: Option<Uuid>) -> (Option<String>, Sides) {
        let Some(id) = owner else {
            return Default::default();
        };
        let Some((mut label, sides)) = self.encounter_with_rules(id) else {
            return Default::default();
        };
        if self.waiting.contains_key(&id) {
            label.push_str(" (draft)");
        }
        (
            Some(label),
            sides.map(Sides::from_encounter).unwrap_or_default(),
        )
    }

    pub fn owner_revision(&self, unsaved: bool) -> OwnerRevision {
        OwnerRevision {
            files: self.plan_revision(),
            open: self.open.title(),
            drafts: self.drafts.changed.revision(),
            unsaved,
        }
    }

    fn owner_index(&self, unsaved: bool) -> OwnerIndex {
        let Some(snapshot) = &self.snapshot else {
            return OwnerIndex::default();
        };
        let mut files = snapshot.templates.choices();
        let mut labels = Vec::new();
        for (&id, editor) in &self.waiting {
            let Some(draft) = &editor.draft else {
                files.hide(id);
                continue;
            };
            let file = snapshot.templates.first_with_id(id);
            let name = shown_name(&draft.name);
            if file.is_some_and(|file| file.name == name) {
                continue;
            }
            files.hide(id);
            let saved = draft.baseline.is_some();
            let offered = if saved { file.is_some() } else { unsaved };
            if !offered {
                continue;
            }
            let mut label = self.editor_label(editor).expect("an encounter draft");
            if !saved && label == name {
                label.push_str(" · Not saved yet");
            }
            labels.push((id, label));
        }
        labels.sort_by(|a, b| a.1.cmp(&b.1));
        if let Some(id) = self.open.id() {
            files.hide(id);
        }
        if let Some(open) = self.open_place() {
            labels.insert(0, open);
        }
        // Search the numbered draft label, without a folder or saved state.
        let drafts = ChoiceList::new(labels.iter().map(|&(id, _)| {
            let open = self.editor(id).expect("an encounter draft");
            let name = open
                .filed_name()
                .map(str::to_owned)
                .unwrap_or_else(|| self.editor_label(open).expect("an encounter draft"));
            (id, name, None)
        }));
        OwnerIndex {
            files,
            drafts,
            labels,
        }
    }

    pub fn owner_choices(&self, words: &str, unsaved: bool) -> OwnerChoices {
        let words = words.trim().to_lowercase();
        let mut cache = self.drafts.owners.borrow_mut();
        let index = kept(&mut cache, self.owner_revision(unsaved), |key| {
            Arc::new(self.owner_index(key.unsaved))
        });
        OwnerChoices {
            files: index.files.holding(&words),
            drafts: index.drafts.find(&words, &[]),
            index: Arc::clone(index),
        }
    }
}
