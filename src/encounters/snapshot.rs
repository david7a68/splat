//! One read of the campaign: its creatures, encounters, groups and saved runs.

use super::list::{NotesRead, Prints};
use super::*;
use crate::content_workspace::{CampaignDocument, CampaignRead};
use crate::difficulty::{
    Difficulty, Member, Scale, Summary, Unknown, character_level, creature_xp,
};
use crate::encounter_run::ad_hoc::RunCreatures;
use crate::encounter_run::{RunCreature, RunFolderFault, UnreadRunFile, party_member};
use crate::file_batch::Print;
use splat::content::list_formats;
use splat_party::members::Source;
use splat_session_records::encounters::Roster as Counted;

/// A creature that a roster can take.
#[cfg_attr(test, derive(Clone))]
pub struct Creature {
    /// The stat block of an NPC.
    pub(super) stat: Option<Uuid>,
    pub unavailable: Option<String>,
    pub id: Uuid,
    pub name: String,
    pub(super) lower: String,
    pub detail: String,
    pub source: Option<String>,
    pub file: Option<String>,
    pub party: bool,
    pub(super) origin: crate::lookup::Origin,
    /// A character with a sheet, or a copy from elsewhere: it joins once.
    pub(super) linked: bool,
    pub(super) character: Option<String>,
    pub(super) facets: Option<Facets>,
    pub(super) cr: Option<f64>,
}

impl Creature {
    pub fn choice_name(&self) -> String {
        crate::library::presentation::list_subtitle(&self.name, self.file.as_deref())
    }

    pub fn stat_id(&self) -> Uuid {
        self.stat.unwrap_or(self.id)
    }

    pub fn kind(&self) -> String {
        use splat_content::content::creature_filter::Facet;
        let Some(facts) = &self.facets else {
            return String::new();
        };
        let sizes = facts.values(Facet::Size).collect::<Vec<_>>().join(" or ");
        let types = facts.values(Facet::Type).collect::<Vec<_>>().join(" or ");
        format!("{sizes} {}", types.to_lowercase())
            .trim()
            .to_owned()
    }

    pub fn can_repeat(&self) -> bool {
        !self.linked && self.stat.is_none() && self.unavailable.is_none()
    }

    pub(super) fn in_row(&self, id: Uuid, name: Option<&str>) -> bool {
        self.linked && id == self.id || self.stat == Some(id) && name == Some(&self.name)
    }

    pub(super) fn in_rows(&self, rows: &[Row], snapshot: &Snapshot) -> bool {
        (self.linked || self.stat.is_some())
            && rows.iter().any(|row| {
                let name = row.overrides.get("name").and_then(Value::as_str);
                row.id_in(&snapshot.catalogue)
                    .is_some_and(|id| self.in_row(id, name))
            })
    }

    fn in_run(&self, snapshot: &Snapshot) -> Arc<RunCreature> {
        let entry = |id| snapshot.run_source(id);
        Arc::new(RunCreature {
            entry: Arc::new(entry(self.id)),
            npc_stat: self.stat.map(entry),
            file: self.file.clone(),
            lower: self.lower.clone(),
            detail: crate::library::presentation::list_subtitle(
                &self.detail,
                self.source.as_deref().filter(|_| self.file.is_none()),
            ),
        })
    }
}

/// What a campaign's run folder held at the last read.
pub(super) struct Runs {
    pub rows: SavedRuns,
    pub index: crate::encounter_run::RunIndex,
    pub unread_files: imbl::OrdMap<PathBuf, UnreadRunFile>,
    pub seen: Seen,
    pub read: Revised<()>,
    pub unread: Option<RunFolderFault>,
    /// The folder is not there, and nothing says that it held runs.
    pub missing: Option<RunFolderFault>,
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            rows: SavedRuns::default(),
            index: Default::default(),
            unread_files: Default::default(),
            seen: Seen::begin([]),
            read: Revised::new(()),
            unread: None,
            missing: None,
        }
    }
}

impl Runs {
    pub fn known(&self) -> bool {
        !self.index.files().is_empty() || self.unread.is_some() || self.missing.is_some()
    }

    /// Read the folder, or after a write only the file that changed.
    pub fn read(&mut self, campaign: &Campaign, folder: Result<PathBuf, String>, how: Again) {
        self.seen = Seen::begin(folder.as_deref().ok().map(|path| (path, ANY)));
        let read = folder.map_err(RunFolderFault::Setting).and_then(|folder| {
            let mut files = self.index.files();
            let all = match how {
                Again::First => true,
                Again::Changes { written } => {
                    written || self.unread.is_some() || self.rows.is_empty()
                }
            };
            files.changes(&folder, campaign.id, &campaign.path, all)
        });
        let Some(read) = read.transpose() else { return };
        self.missing = None;
        self.unread = None;
        self.read.revise(|_| Changed::Yes);
        match read {
            Ok(folder) => {
                self.rows = folder.runs;
                self.unread_files = folder.unread;
            }
            Err(error) => {
                self.rows = SavedRuns::failed(error.clone());
                self.unread_files = Default::default();
                let gone = matches!(error, RunFolderFault::Missing(_));
                let told = || matches!(how, Again::First) && timeline_names_runs(campaign);
                *(if gone && !told() {
                    &mut self.missing
                } else {
                    &mut self.unread
                }) = Some(error);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Again {
    First,
    /// `written`: Splat wrote in the folder itself.
    Changes {
        written: bool,
    },
}

fn timeline_names_runs(campaign: &Campaign) -> bool {
    crate::sessions::folder(campaign)
        .ok()
        .and_then(|folder| fs::read_to_string(folder.join("Timeline.md")).ok())
        .is_some_and(|text| {
            let mut lines = text.lines();
            lines.any(|line| line.trim_start().starts_with("run:"))
        })
}

/// The name of an NPC that a row can carry, by stat block.
pub(super) type NpcNames = HashMap<Uuid, BTreeSet<String>>;

pub struct Preview {
    pub file: crate::lookup::NoteFile,
    pub roster: Vec<(u64, Participant)>,
    pub notes: Arc<str>,
    pub loot: Vec<String>,
    /// The sides of the encounter, as its file has them.
    pub(super) sides: Mapping,
}

#[derive(Clone, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct Participant {
    pub name: String,
    pub side: String,
    pub cr: Option<String>,
    pub hp: StartHp,
    pub ac: Option<i64>,
    pub loot: Option<String>,
    pub note: Option<String>,
    pub creature: Option<Uuid>,
}

impl Participant {
    pub fn counted_name(&self, count: u64) -> String {
        Member {
            count: count as usize,
            name: self.name.clone(),
        }
        .short()
    }

    fn new(entry: &Entry, side: &str, changes: &Overrides, initial: &Mapping) -> Self {
        let stats = changes.resolve_for(entry, side).ok();
        let max = stats.as_ref().and_then(|stats| stats.max_hp);
        Self {
            creature: Some(entry.id),
            name: changes
                .name
                .as_deref()
                .map_or_else(|| entry.name.clone(), |name| name.trim().to_owned()),
            side: design::reader::human_label(changes.side.as_deref().unwrap_or(side)),
            cr: crate::library::presentation::challenge_text(entry)
                .and_then(|text| text.split_whitespace().next())
                .map(str::to_owned),
            hp: StartHp::of(entry, max, changes.max_hp.is_some(), initial),
            ac: stats.and_then(|stats| stats.armor_class),
            loot: changes.loot.clone(),
            note: changes.note.clone(),
        }
    }
}

pub(super) struct Snapshot {
    pub revision: Revision,
    pub catalogue: Arc<Catalogue>,
    /// World words newer than this private catalogue. The Add to fight draft
    /// carries the full NPC entry, even though its row needs only the name.
    world_words: HashMap<Uuid, (Entry, Arc<str>)>,
    /// Names of creatures by id or key, also of creatures that are gone since.
    pub known_names: BTreeMap<String, String>,
    pub claimed_paths: HashSet<String>,
    pub claims: OnceLock<HashMap<Uuid, Vec<String>>>,
    pub entry_names: HashSet<String>,
    pub copy_names: splat_content_ui::copy_dialog::CopyNames,
    pub creatures: Arc<search::CreatureIndex>,
    pub roster_choices: OnceLock<Arc<content::creature_filter::Choices>>,
    pub group_choices: OnceLock<Arc<content::creature_filter::Choices>>,
    npc_names: NpcNames,
    pub templates: Templates,
    pub encounter_names: NameIndex,
    pub previews: HashMap<String, Preview>,
    pub notes_read: Option<NotesRead>,
    pub issues: Vec<String>,
    pub options: crate::encounter_settings::Options,
    pub campaign_path: String,
    pub campaign_text: String,
    pub runs: Runs,
    pub groups: Arc<GroupList>,
    pub group_names: NameIndex,
    pub group_links: content::formats::Readable,
    pub plan_groups: Vec<Arc<RunGroup>>,
    pub run_creatures: OnceLock<Arc<RunCreatures>>,
    run_party: OnceLock<Arc<Vec<Arc<RunCreature>>>>,
    pub scale: Arc<Scale>,
}

#[cfg(any(test, feature = "test-support"))]
pub fn load_for_bench(campaign: &Campaign, modules: &[Module]) -> Result<(), String> {
    Snapshot::load(campaign, modules, None).map(drop)
}

fn creature_detail(entry: &Entry, member: Option<&Source>) -> String {
    let party = member.map(|member| match member {
        Source::Linked { .. } => "Party copy",
        Source::ByHand { guest: false } => "Party",
        Source::ByHand { guest: true } => "Guest",
    });
    let stats = stat_facts(entry, None, StartHp::most(entry).words(&Carry::default()));
    let party = party.map(str::to_owned).into_iter();
    party.chain(stats).collect::<Vec<_>>().join(" · ")
}

impl Snapshot {
    /// `since` is what the page knows of the notes, or `None` at the first read.
    pub fn load(
        campaign: &Campaign,
        modules: &[Module],
        since: Option<Arc<Prints>>,
    ) -> Result<Self, String> {
        let first = since.is_none();
        let (document, catalogue) = Catalogue::load_with_document(modules, campaign)?;
        let mut snapshot = Self::of(campaign, document, catalogue)?;
        snapshot.notes_read = Some(NotesRead::new(&snapshot, since));
        if first {
            snapshot.read_runs(campaign, Again::First);
        }
        Ok(snapshot)
    }

    pub fn read_runs(&mut self, campaign: &Campaign, how: Again) {
        let folder = self.runs_directory(campaign);
        self.runs.read(campaign, folder, how);
    }

    pub fn of(
        campaign: &Campaign,
        document: CampaignDocument,
        catalogue: Arc<Catalogue>,
    ) -> Result<Self, String> {
        let closure = catalogue.closure(&document.selections, campaign.id);
        let used = |id: &Uuid, private: bool, owner: Uuid| {
            private && owner == campaign.id
                || closure.direct.contains(id)
                || closure.required.contains_key(id)
        };
        let mut creatures = creatures(campaign, &catalogue, used);
        let mut npc_names = NpcNames::default();
        let npcs = npcs(campaign, &catalogue, &creatures, &mut npc_names, used);
        creatures.extend(npcs);
        distinguish_creatures(&mut creatures, &catalogue);
        creatures.sort_by(|a, b| {
            let order = |c: &Creature| (!c.party, c.origin, c.id);
            (!a.party, &a.lower)
                .cmp(&(!b.party, &b.lower))
                .then_with(|| order(a).cmp(&order(b)))
        });
        let options = crate::encounter_settings::Options::from_document(
            campaign, &catalogue, &document, &closure,
        )?;
        let scale = Scale {
            budgets: crate::encounter_settings::xp_budgets(campaign, &catalogue, &closure),
            party: campaign_party(campaign, &catalogue, &creatures),
            stated: options.rules.weigh_for,
        };
        let mut known_names = BTreeMap::new();
        for creature in &creatures {
            let key = catalogue.entries.get(&creature.id);
            let key = key.and_then(|indexed| indexed.entry.key.clone());
            for reference in key.into_iter().chain([creature.id.to_string()]) {
                known_names.insert(reference, creature.name.clone());
            }
        }
        let entries = catalogue.entries.values();
        let mut snapshot = Self {
            revision: Revised::new(()).revision(),
            known_names,
            claims: OnceLock::new(),
            claimed_paths: catalogue
                .duplicate_world()
                .map(|e| e.entry.path.clone())
                .collect(),
            copy_names: splat_content_ui::copy_dialog::CopyNames::new(
                &catalogue,
                campaign,
                Some(&document),
                &closure,
            ),
            entry_names: entries
                .map(|indexed| indexed.entry.name.trim().to_lowercase())
                .collect(),
            creatures: search::CreatureIndex::new(creatures.into_iter().map(Arc::new).collect()),
            roster_choices: OnceLock::new(),
            group_choices: OnceLock::new(),
            npc_names,
            templates: Templates::default(),
            encounter_names: NameIndex::default(),
            previews: HashMap::new(),
            notes_read: None,
            issues: catalogue
                .errors
                .iter()
                .chain(&closure.errors)
                .cloned()
                .collect(),
            options,
            campaign_path: document.path,
            campaign_text: document.text,
            runs: Runs::default(),
            groups: Arc::default(),
            group_names: NameIndex::default(),
            group_links: content::formats::Readable::new(
                catalogue
                    .campaign_files
                    .iter()
                    .flat_map(|folder| &folder.entries),
            ),
            plan_groups: Vec::new(),
            run_creatures: OnceLock::new(),
            run_party: OnceLock::new(),
            scale: Arc::new(scale),
            catalogue: Arc::clone(&catalogue),
            world_words: HashMap::new(),
        };
        let own = catalogue.entries.values();
        let own =
            own.filter(|e| e.private && e.owner == campaign.id && e.entry.kind == "encounter");
        let templates: Vec<_> = own.map(|e| snapshot.template(&e.entry, None)).collect();
        let ready = templates.iter().map(|t| (t.id, &*t.name));
        let copies = snapshot.claimed_fights().map(|e| (e.id, &*e.name));
        snapshot.encounter_names = NameIndex::new(ready.chain(copies));
        snapshot.templates = Templates::new(templates);
        snapshot.read_groups(campaign.id);
        Ok(snapshot)
    }

    /// These files still appear in the plan and hold their names until the DM resolves the copy.
    pub(super) fn claimed_fights(&self) -> impl Iterator<Item = &Entry> {
        self.catalogue
            .claimed(&["encounter"])
            .map(|copy| &copy.entry)
    }

    /// The list row and the preview of an encounter, from its file or from a draft just saved.
    pub fn template(&mut self, entry: &Entry, text: Option<&str>) -> Template {
        let setup = entry.fields.get(Plan::FIELD).cloned();
        let setup = setup.and_then(|setup| serde_yaml_ng::from_value::<Setup>(setup).ok());
        let difficulty = setup
            .as_ref()
            .map(|setup| self.difficulty(&setup.roster, &setup.plan.sides, None));
        let difficulty = difficulty.unwrap_or_default();
        let summary = setup.as_ref().map(|setup| {
            let (preview, parts) = self.preview(entry, &setup.roster, &setup.plan);
            self.previews.insert(entry.path.clone(), preview);
            Counted::new(parts, setup.roster.len(), &difficulty)
        });
        let own = text
            .is_none()
            .then(|| self.catalogue.text_of(entry.id))
            .flatten();
        Template {
            path: entry.path.clone(),
            id: entry.id,
            name: entry.name.clone(),
            summary,
            difficulty,
            repeatable: setup.is_some_and(|setup| setup.plan.repeatable),
            seen: text
                .or(own.as_deref())
                .map(|text| Print::of(text.as_bytes())),
            changed: self
                .catalogue
                .file_path_of(entry.id)
                .and_then(crate::hermetic::file_time)
                .map_or(0, |time| time / (24 * 60 * 60)),
        }
    }

    fn preview(&self, entry: &Entry, rows: &[Row], plan: &Plan) -> (Preview, Summary) {
        let (roster, summary) = self.roster(rows, plan);
        let (notes, loot, _) = notes_and_loot(&list_formats::prose(entry));
        let preview = Preview {
            file: crate::lookup::NoteFile::of(entry),
            roster,
            notes: notes.trim_end().into(),
            loot,
            sides: plan.sides.clone(),
        };
        (preview, summary)
    }

    pub(super) fn roster(&self, rows: &[Row], plan: &Plan) -> (Vec<(u64, Participant)>, Summary) {
        let mut summary = Summary::default();
        let mut characters = BTreeSet::new();
        let mut grouped = BTreeMap::new();
        let mut changed = false;
        for row in rows {
            let entry = row.entry(&self.catalogue);
            let (count, side) = (row.number(), row.side_now(""));
            let overrides = Overrides::parse(&row.overrides);
            changed |= overrides
                .as_ref()
                .map_or(!row.overrides.is_empty(), Overrides::changes_creature);
            let none = Mapping::new();
            let member = match (entry, overrides) {
                (Some(entry), Ok(changes)) => Participant::new(
                    entry,
                    side,
                    &changes,
                    self.starting(row, plan.combat_sync).unwrap_or(&none),
                ),
                _ => Participant {
                    creature: entry.map(|entry| entry.id),
                    name: row.name(self),
                    side: design::reader::human_label(side),
                    ..Participant::default()
                },
            };
            let party = row_count::is_party(side);
            if party {
                let once = entry.filter(|entry| party_member(entry));
                summary.party += once.map_or(usize::try_from(count).unwrap_or(1), |entry| {
                    usize::from(characters.insert(entry.id))
                });
            }
            let key = (member, row.base_name(self), party);
            let total = grouped.entry(key).or_insert(0u64);
            *total = total.saturating_add(count);
        }
        if !characters.is_empty() {
            let away = |creature: &&Arc<Creature>| !characters.contains(&creature.id);
            summary.missing = self.party().filter(away).count();
        }
        let mut roster = Vec::with_capacity(grouped.len());
        for ((member, base, party), count) in grouped {
            if !party {
                summary.members.push(Member {
                    count: usize::try_from(count).unwrap_or(1),
                    name: match member.name == base {
                        true => base,
                        false => format!("{} (as {base})", member.name),
                    },
                });
            }
            roster.push((count, member));
        }
        if changed {
            summary.facts.push("Changed");
        }
        roster.sort_by(|(_, a), (_, b)| (&a.side, &a.name).cmp(&(&b.side, &b.name)));
        (roster, summary)
    }

    fn read_groups(&mut self, campaign: Uuid) {
        let groups = group_list(self, campaign);
        self.plan_groups = plan_offer(&groups, claimed_groups(&self.catalogue, campaign));
        let previews = groups.iter().map(|group| {
            let members = group.members.iter().map(|member| {
                let (entry, changes) = (&member.entry, &member.overrides);
                let row = Participant::new(entry, &group.side, changes, &Mapping::new());
                (member.count, row)
            });
            let preview = Preview {
                file: crate::lookup::NoteFile::new(group.id, &group.path),
                roster: members.collect(),
                notes: group.notes.trim_end().into(),
                loot: Vec::new(),
                sides: Mapping::new(),
            };
            (group.path.clone(), preview)
        });
        self.previews.extend(previews);
        let offered = self.plan_groups.iter();
        self.group_names = NameIndex::new(offered.map(|group| (group.id, &*group.name)));
        self.groups = GroupList::new(groups, &self.catalogue);
    }

    pub fn keep_names(&mut self, old: &Self) {
        for (reference, name) in &old.known_names {
            let known = self.known_names.entry(reference.clone());
            known.or_insert_with(|| name.clone());
        }
    }

    pub fn runs_directory(&self, campaign: &Campaign) -> Result<PathBuf, String> {
        self.options.directory(campaign)
    }

    /// The sheet takes precedence over saved starting values only while the row syncs.
    pub(super) fn starting<'a>(&self, row: &'a Row, sync: bool) -> Option<&'a Mapping> {
        if sync
            && let Some(id) = row.id_in(&self.catalogue)
            && self.creature(id).is_some_and(|c| c.character.is_some())
        {
            return None;
        }
        Some(&row.initial)
    }

    pub fn creature(&self, id: Uuid) -> Option<&Arc<Creature>> {
        self.creatures.creature(id)
    }

    /// The creature that a row holds for `id`: an NPC joins as its stat block.
    pub fn stat_id(&self, id: Uuid) -> Uuid {
        self.creature(id).map_or(id, |row| row.stat_id())
    }

    pub fn npc_name_for(&self, entry: &Entry, overrides: &Mapping) -> Option<&str> {
        let name = overrides.get("name").and_then(Value::as_str);
        self.npc_name(entry.id, name)
    }

    pub fn npc_name(&self, stat: Uuid, name: Option<&str>) -> Option<&str> {
        Some(self.npc_names.get(&stat)?.get(name?)?.as_str())
    }

    /// Always compare with the original catalogue. A revert removes any
    /// newer text, and a rejected read changes nothing in the snapshot.
    pub(super) fn keep_roster(&mut self, read: &CampaignRead<'_>) -> bool {
        let mut words = HashMap::new();
        let same = read.same_for_roster(&self.catalogue, &self.campaign_text, |old, new, text| {
            if old.kind != "world"
                || old.id != new.id
                || old.name != new.name
                || old.key != new.key
                || *old.fields != *new.fields
                || old.copy != new.copy
                || old.inventory_containers != new.inventory_containers
                || !crate::world::same_roster_fields(old, new)
            {
                return false;
            }
            words.insert(new.id, (new.clone(), text));
            true
        });
        if same && self.world_words != words {
            self.world_words = words;
            if self.run_creatures.take().is_some() {
                self.revision = Revised::new(()).revision();
            }
        }
        same
    }

    fn run_source(&self, id: Uuid) -> Entry {
        self.world_words.get(&id).map_or_else(
            || self.catalogue.entries[&id].entry.clone(),
            |(entry, _)| entry.clone(),
        )
    }

    pub(super) fn text_of(&self, id: Uuid) -> Option<String> {
        self.world_words.get(&id).map_or_else(
            || self.catalogue.text_of(id),
            |(_, text)| Some(text.to_string()),
        )
    }

    pub fn run_entry(&self, id: Uuid, name: Option<&str>) -> Entry {
        let entry = self.run_source(id);
        match self.npc_name(id, name) {
            Some(npc) => crate::world::npc_definition(entry, npc),
            None => entry,
        }
    }

    /// The path and words of a campaign note, as the last read found them.
    pub fn own_file(&self, id: Uuid) -> Option<(&str, String)> {
        let indexed = self.catalogue.entries.get(&id).filter(|e| e.private)?;
        Some((&indexed.entry.path, self.text_of(id)?))
    }

    /// Whether a saved encounter or group has this creature in a row.
    pub fn file_uses(&self, id: Uuid) -> bool {
        let rows = |entry: &Entry| -> Result<Vec<Row>, String> {
            Ok(if entry.kind == "encounter" {
                doc::setup_of::<Setup>(entry, Plan::FIELD)?.roster
            } else {
                let group = doc::setup_of::<GroupSetup>(entry, Team::FIELD)?;
                group.members.into_iter().map(doc::Member::row).collect()
            })
        };
        let notes = self.catalogue.entries.values().filter(|e| e.private);
        let mut notes = notes.filter(|e| e.entry.kind.starts_with("encounter"));
        notes.any(|e| {
            let rows = rows(&e.entry).unwrap_or_default();
            rows.iter()
                .any(|row| row.id_in(&self.catalogue) == Some(id))
        })
    }

    pub fn run_creatures(&self) -> &Arc<RunCreatures> {
        self.run_creatures.get_or_init(|| {
            let usable = |c: &&Arc<Creature>| !c.linked && c.unavailable.is_none();
            let usable = self.creatures.iter().filter(usable);
            Arc::new(RunCreatures::new(
                usable.map(|creature| creature.in_run(self)).collect(),
            ))
        })
    }

    /// The catalogue puts the campaign party first.
    pub(super) fn party(&self) -> impl Iterator<Item = &Arc<Creature>> {
        self.creatures.iter().take_while(|creature| creature.party)
    }

    pub fn run_party(&self) -> &Arc<Vec<Arc<RunCreature>>> {
        self.run_party.get_or_init(|| {
            let party = self.party();
            Arc::new(party.map(|creature| creature.in_run(self)).collect())
        })
    }

    /// The level of each character of the party in these rows.
    pub(super) fn party_levels(&self, rows: &[Row], plan: &Mapping) -> Vec<Option<u64>> {
        let mut seen = BTreeSet::new();
        let party = rows
            .iter()
            .filter(|row| sides::encounter(plan, row.side_now("")) == Role::Party);
        let levels = party.filter_map(|row| match row.entry(&self.catalogue) {
            Some(entry) => character_level(entry).filter(|_| seen.insert(entry.id)),
            None => Some(None),
        });
        levels.collect()
    }

    pub fn difficulty(
        &self,
        rows: &[Row],
        plan: &Mapping,
        extra: Option<(&Entry, u64)>,
    ) -> Difficulty {
        let catalogue = &self.catalogue;
        let file_name = |note: &crate::content_workspace::UnreadableNote| {
            Some(note.path.file_stem()?.to_string_lossy().into_owned())
        };
        let (mut party, mut party_names) = (Vec::new(), Vec::new());
        let (mut foes, mut foe_names) = (Vec::new(), Vec::new());
        let mut characters = BTreeSet::new();
        for row in rows {
            let entry = row.entry(catalogue);
            let count = usize::try_from(row.number()).unwrap_or(1);
            match (sides::encounter(plan, row.side_now("")), entry) {
                (Role::Party, Some(entry)) => {
                    if let Some(level) = character_level(entry)
                        && characters.insert(entry.id)
                    {
                        party.push(level);
                        party_names.push(Some(entry.name.clone()));
                    }
                }
                (Role::Party, None) => {
                    party.extend(std::iter::repeat_n(None, count));
                    let note = row.creature.as_ref();
                    let note = note.and_then(|reference| catalogue.unreadable_ref(reference));
                    party_names.extend(std::iter::repeat_n(note.and_then(file_name), count));
                }
                (Role::Foe, entry) => {
                    let xp = entry.and_then(creature_xp);
                    foes.extend(std::iter::repeat_n(xp, count));
                    foe_names.extend(std::iter::repeat_n(row.name(self), count));
                }
                _ => {}
            }
        }
        if let Some((entry, count)) = extra {
            let count = usize::try_from(count).unwrap_or(1);
            foes.extend(std::iter::repeat_n(creature_xp(entry), count));
            foe_names.extend(std::iter::repeat_n(entry.name.clone(), count));
        }
        let roster_party = !party.is_empty();
        self.scale.weigh(&party, foes).named(|what, at| match what {
            Unknown::Xp => foe_names.get(at).cloned(),
            Unknown::Level if roster_party => party_names.get(at).cloned()?,
            Unknown::Level => {
                let id = self.scale.party.keys().nth(at)?;
                let known = catalogue
                    .entries
                    .get(id)
                    .map(|entry| entry.entry.name.clone());
                known.or_else(|| file_name(catalogue.unreadable.get(id)?))
            }
        })
    }
}

/// A filter or a page break may hide a namesake. Give both choices their
/// file clue once, from the complete set of creatures in the campaign.
fn distinguish_creatures(rows: &mut [Creature], catalogue: &Catalogue) {
    let mut shared = HashMap::<_, Vec<usize>>::new();
    for (at, row) in rows.iter().enumerate() {
        shared.entry(row.lower.as_str()).or_default().push(at);
    }
    let mut files = Vec::new();
    for places in shared.into_values().filter(|places| places.len() > 1) {
        let mut sources = HashMap::<_, Vec<usize>>::new();
        for at in places {
            let entry = &catalogue.entries[&rows[at].id];
            sources.entry(entry.owner).or_default().push(at);
        }
        let several = sources.len() > 1;
        for (owner, places) in sources {
            let paths: Vec<_> = places
                .iter()
                .map(|&at| catalogue.entries[&rows[at].id].entry.path.as_str())
                .collect();
            let source = || {
                if catalogue.entries[&rows[places[0]].id].private {
                    "Campaign".to_owned()
                } else {
                    catalogue.package_label(owner)
                }
            };
            if paths.len() == 1 {
                files.push((places[0], source()));
            } else {
                let ends = crate::library::path_ends(&paths);
                let prefix = if several {
                    format!("{} · ", source())
                } else {
                    String::new()
                };
                files.extend(
                    places
                        .into_iter()
                        .zip(ends.into_iter().map(|file| format!("{prefix}{file}"))),
                );
            }
        }
    }
    for (at, file) in files {
        rows[at].file = Some(file);
    }
}

fn creatures(
    campaign: &Campaign,
    catalogue: &Catalogue,
    used: impl Fn(&Uuid, bool, Uuid) -> bool,
) -> Vec<Creature> {
    let main = crate::content_workspace::builtin_manifest().id;
    let linked_to = campaign.dndbeyond_campaign_id.as_deref();
    let entries = catalogue.entries.iter();
    entries
        .filter(|(id, e)| e.entry.kind == "creature" && used(id, e.private, e.owner))
        .map(|(id, e)| {
            let entry = &e.entry;
            let member = e
                .private
                .then(|| splat_party::members::source(entry, linked_to));
            let member = member.flatten();
            let party = member.is_some();
            Creature {
                stat: None,
                file: None,
                unavailable: None,
                id: *id,
                name: entry.name.clone(),
                lower: entry.name.to_lowercase(),
                facets: Facets::of(entry),
                detail: creature_detail(entry, member.as_ref()),
                cr: crate::library::presentation::challenge_text(entry)
                    .and_then(|text| text.split_whitespace().next())
                    .and_then(content::creature_filter::challenge_value),
                origin: crate::lookup::entry_origin(Some(entry), e.private),
                source: match (party, e.private) {
                    (true, _) => None,
                    (false, true) => Some("Campaign".to_owned()),
                    (false, false) if e.owner == main => None,
                    (false, false) => Some(catalogue.package_label(e.owner)),
                },
                party,
                linked: party_member(entry),
                character: match &member {
                    Some(Source::Linked { character_id }) => Some(character_id.clone()),
                    _ => None,
                },
            }
        })
        .collect()
}

fn npcs(
    campaign: &Campaign,
    catalogue: &Catalogue,
    creatures: &[Creature],
    names: &mut NpcNames,
    used: impl Fn(&Uuid, bool, Uuid) -> bool,
) -> Vec<Creature> {
    let stats = creatures.iter().filter(|c| !c.linked).map(|c| (c.id, c));
    let stats: HashMap<_, _> = stats.collect();
    let blocks = crate::lookup::world_stat_blocks(catalogue, campaign);
    blocks
        .into_iter()
        .filter_map(|(entry, value, id)| {
            let npc = &entry.entry;
            if let Some(id) = id
                && crate::world::world_type(npc) == crate::world::WorldType::NPC
            {
                names.entry(id).or_default().insert(npc.name.clone());
            }
            if !catalogue.entries.contains_key(&npc.id)
                || !used(&npc.id, entry.private, entry.owner)
            {
                return None;
            }
            let stat = id.and_then(|id| stats.get(&id).copied());
            let unavailable = stat.is_none().then(|| {
                let name = crate::world::link_name(value, "This NPC’s");
                format!("{name} stat block not found")
            });
            Some(Creature {
                stat: stat.map(|stat| stat.id),
                file: None,
                id: npc.id,
                name: npc.name.clone(),
                lower: npc.name.to_lowercase(),
                detail: stat.map_or_else(
                    || unavailable.clone().unwrap_or_default(),
                    |stat| format!("NPC · as {} · {}", stat.name, stat.detail),
                ),
                unavailable,
                facets: stat.and_then(|stat| stat.facets.clone()),
                cr: stat.and_then(|stat| stat.cr),
                origin: crate::lookup::entry_origin(Some(npc), entry.private),
                source: None,
                party: false,
                linked: false,
                character: None,
            })
        })
        .collect()
}

fn campaign_party(
    campaign: &Campaign,
    catalogue: &Catalogue,
    creatures: &[Creature],
) -> BTreeMap<Uuid, Option<u64>> {
    let readable = creatures.iter().filter(|c| c.party).map(|creature| {
        let level = character_level(&catalogue.entries[&creature.id].entry);
        (creature.id, level.flatten())
    });
    let unreadable = catalogue.unreadable.iter().filter(|(_, note)| {
        !note.duplicate
            && note.path.strip_prefix(&campaign.path).is_ok_and(|path| {
                fs::read_to_string(&note.path)
                    .is_ok_and(|text| splat_party::members::looks_like_member(path, &text))
            })
    });
    readable
        .chain(unreadable.map(|(id, _)| (*id, None)))
        .collect()
}
