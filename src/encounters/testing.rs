//! States for GUI tests that no short sequence of steps makes.

use super::*;
use crate::encounter_run::ad_hoc::RunCreatures;
use crate::encounter_run::{Condition, Run, SavedRunInfo, Standing};

fn plain(path: String, id: Uuid, name: String) -> Template {
    Template {
        path,
        id,
        name,
        summary: None,
        difficulty: Default::default(),
        repeatable: false,
        seen: None,
        changed: 0,
    }
}

impl Encounters {
    #[cfg(feature = "test-support")]
    pub fn world_texts(&self) -> &crate::world::texts::Texts {
        &self.world_texts
    }

    pub fn wait_for_load(&mut self) {
        self.reading.wait();
    }

    pub fn searchable_creature(&self, name: &str) -> bool {
        let snapshot = self.snapshot.as_ref();
        snapshot.is_some_and(|snapshot| snapshot.creatures.iter().any(|c| c.name == name))
    }

    pub fn refresh_now(&mut self, active: &Campaign, modules: &[Module]) {
        if self.active.as_ref().is_none_or(|own| own.id != active.id) {
            self.change_campaign(Some(active.clone()));
        }
        self.modules = modules.to_vec();
        let basis = Basis::begin(active, modules);
        let since = self.snapshot.is_some().then(|| self.note_words.seen());
        let snapshot = Snapshot::load(active, modules, since).expect("a read of the campaign");
        self.reading = Default::default();
        self.install(snapshot, basis);
        self.read_run_list(active, false);
    }

    pub fn saved_names(&self) -> Vec<String> {
        let snapshot = self.snapshot.iter();
        let templates = snapshot.flat_map(|snapshot| snapshot.templates.iter());
        templates.map(|template| template.name.clone()).collect()
    }

    /// Each row of the roster with its initiative group.
    pub fn roster_slots(&self) -> Vec<(String, Option<String>)> {
        let rows = self.rows(Table::Roster).iter();
        rows.map(|row| {
            let group = row.extra.get("initiative_group").and_then(Value::as_str);
            (row.key.clone(), group.map(str::to_owned))
        })
        .collect()
    }

    pub fn roster_names(&self) -> Option<Vec<String>> {
        let rows = self.open.draft.as_ref()?.rows.iter();
        let snapshot = self.snapshot.as_ref()?;
        Some(rows.map(|row| row.name(snapshot)).collect())
    }

    /// The members of the open group, by the names its file has for them.
    pub fn group_members(&self) -> Option<Vec<(String, u64)>> {
        let rows = self.open.group.as_ref()?.rows.iter();
        let named = rows.map(|row| {
            let label = row.creature.as_ref().map(EntryRef::label);
            (label.unwrap_or_default(), row.number())
        });
        Some(named.collect())
    }

    fn read(&mut self) -> &mut Snapshot {
        self.snapshot.as_mut().expect("a read of the encounters")
    }

    fn own_run(&mut self) -> &mut Run {
        self.run.as_mut().expect("an open run")
    }

    pub fn simulate_sync_conflict(&mut self, name: &str) {
        self.own_run().simulate_sync_conflict(name);
    }

    pub fn simulate_connection(&mut self) {
        self.own_run().simulate_connection();
    }

    pub fn simulate_sync_state(&mut self, name: &str, state: crate::combat_sync::SyncState) {
        self.own_run().simulate_sync_state(name, state);
    }

    pub fn simulate_untimed(&mut self) -> Vec<Vec<Condition>> {
        self.own_run().simulate_untimed()
    }

    pub fn simulate_conditions(&mut self, conditions: Vec<Vec<Condition>>) {
        self.own_run().simulate_conditions(conditions);
    }

    pub fn simulate_rename(&mut self, name: &str, to: &str) {
        self.own_run().simulate_rename(name, to);
    }

    pub fn simulate_read(&mut self, name: &str, more_damage: i64) {
        self.own_run().simulate_read(name, more_damage);
    }

    pub fn simulate_run_error(&mut self, message: &str) {
        self.own_run().simulate_error(message);
    }

    pub fn simulate_sheet_update(&mut self, name: &str) {
        self.own_run().note_sheet_update(&[name.to_owned()]);
    }

    pub fn simulate_run_creatures(&mut self, names: impl Iterator<Item = String>) {
        let snapshot = self.read();
        let mut rows = snapshot.run_creatures().rows().to_vec();
        let wolf = rows.iter().find(|row| row.lower == "wolf").unwrap().clone();
        rows.extend(names.enumerate().map(|(n, name)| {
            let mut entry = (*wolf.entry).clone();
            entry.id = Uuid::from_u128(n as u128 + 1);
            entry.name = name;
            Arc::new(crate::encounter_run::RunCreature {
                lower: entry.name.to_lowercase(),
                entry: Arc::new(entry),
                npc_stat: None,
                source: None,
                detail: wolf.detail.clone(),
            })
        }));
        let creatures = RunCreatures::new(rows);
        snapshot.run_creatures = OnceLock::from(Arc::new(creatures));
        snapshot.revision = Revised::new(()).revision();
    }

    fn simulate_runs(&mut self, rows: Vec<SavedRunInfo>) {
        let runs = &mut self.read().runs;
        runs.rows = SavedRuns::new(rows);
        runs.read.revise(|_| Changed::Yes);
    }

    /// Many encounters, each with a note and a group of its own, and many fights of them.
    pub fn simulate_scale(&mut self, encounters: usize, runs: usize) -> Vec<Uuid> {
        let snapshot = self.read();
        let mut templates = std::mem::take(&mut snapshot.templates).into_rows();
        let mut groups: Vec<_> = snapshot.groups.shared().iter().cloned().collect();
        let mut rows: Vec<_> = snapshot.runs.rows.iter().cloned().collect();
        let made = groups
            .iter()
            .filter(|group| group.path.starts_with("Scale group "))
            .count();
        let ran = rows
            .iter()
            .filter(|run| run.path.to_string_lossy().starts_with("scale-"));
        let ran = ran.count();
        for n in made..made + encounters {
            let (id, name) = (Uuid::new_v4(), format!("Scale fight {n}"));
            let group = format!("Scale group {n}");
            groups.push(Arc::new(RunGroup {
                encounter: Some(id),
                encounter_name: Some(name.clone()),
                ..RunGroup::empty(Uuid::new_v4(), format!("{group}.md"), group)
            }));
            let path = format!("{name}.md");
            let notes = format!("The watch of post {n} holds the gate until the bell rings.");
            let preview = Preview {
                file: crate::lookup::NoteFile::new(id, &path),
                roster: Vec::new(),
                notes: notes.as_str().into(),
                loot: Vec::new(),
                sides: Mapping::new(),
            };
            snapshot.previews.insert(path.clone(), preview);
            templates.push(Template {
                seen: Some(crate::file_batch::Print::of(notes.as_bytes())),
                ..plain(path, id, name)
            });
        }
        let now = crate::hermetic::now();
        let mut ids = Vec::new();
        for n in 0..runs {
            let template = &templates[templates.len() - 1 - n % encounters.max(1)];
            let id = Uuid::new_v4();
            ids.push(id);
            let ended = [Standing::Ended, Standing::Unfinished][n % 2];
            let path = format!("scale-{}.json", ran + n);
            rows.push(SavedRunInfo {
                id: Some(id),
                source: template.id,
                round: 2,
                label: "Round 2".into(),
                saved_at: Some(now.saturating_sub(n as u64 * 60)),
                ..SavedRunInfo::fixture(path, template.name.clone(), ended)
            });
        }
        snapshot.templates = Templates::new(templates);
        snapshot.groups = GroupList::new(groups, &snapshot.catalogue);
        snapshot.revision = Revised::new(()).revision();
        self.note_words
            .follow(None, self.snapshot.as_ref().expect("a read"));
        self.simulate_runs(rows);
        ids
    }

    pub fn simulate_ended_run(&mut self, name: &str, ended: bool) {
        const PATH: &str = "simulated.json";
        let snapshot = self.read();
        let rows = snapshot.runs.rows.iter();
        let mut rows: Vec<_> = rows
            .filter(|row| row.path != Path::new(PATH))
            .cloned()
            .collect();
        if ended {
            let template = snapshot
                .templates
                .iter()
                .find(|template| template.name == name);
            rows.push(SavedRunInfo {
                id: Some(Uuid::new_v4()),
                source: template.expect("a listed encounter").id,
                round: 2,
                label: "Round 2".into(),
                saved_at: Some(crate::hermetic::now()),
                ..SavedRunInfo::fixture(PATH, name.to_owned(), Standing::Ended)
            });
        }
        self.simulate_runs(rows);
    }
}
