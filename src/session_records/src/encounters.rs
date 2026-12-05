use crate::encounter_run::SavedRunInfo;
use uuid::Uuid;

/// One encounter, as a session's plan offers it.
pub struct PlanFight {
    /// Its unfinished run, by the encounter the run's save names.
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    /// With no `saved`: the unfinished run of a save that names no encounter, saved under this
    /// fight's name, while no other fight of the plan has that name (`planned_saved_run`).
    pub unsourced: Option<crate::encounter_run::SavedRunInfo>,
    /// The encounter's ID, which `Edit encounter` opens it by.
    pub id: uuid::Uuid,
    pub name: String,
    pub path: String,
    /// Its roster's typed parts (G118), so the plan's row names a member once.
    pub summary: crate::difficulty::Summary,
    /// The roster's revision (`Roster::revision`), for the plan's kept line; `None` with no
    /// roster.
    pub revision: Option<splat_design::ownership::Revision>,
    pub difficulty: crate::difficulty::Difficulty,
}
/// The plan's name fallback, resolved once for each change of the runs: a fight with no run by
/// its id takes the unfinished run of a save that names no encounter, saved under its name,
/// while no other fight has that name (issue #1041). The names are counted once and each run is
/// looked up, so this costs O(fights).
pub fn resolve_unsourced(fights: &mut [PlanFight], runs: &crate::saved_runs::RunsNow<'_>) {
    let mut named: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for fight in fights.iter() {
        *named.entry(fight.name.clone()).or_default() += 1;
    }
    for fight in fights.iter_mut() {
        fight.unsourced = (fight.saved.is_none() && named[&fight.name] == 1)
            .then(|| runs.unsourced_unfinished(&fight.name).cloned())
            .flatten();
    }
}

/// Each fight by its saved run's id, as its position (the first fight with it): a played
/// event's row looks its fight up (issue #1041).
pub fn fight_of_run(fights: &[PlanFight]) -> std::collections::HashMap<Uuid, usize> {
    let mut by_run = std::collections::HashMap::new();
    for (at, fight) in fights.iter().enumerate() {
        if let Some(run) = fight.saved.as_ref().and_then(|saved| saved.id) {
            by_run.entry(run).or_insert(at);
        }
    }
    by_run
}

/// Which sessions plan each fight: the plan links of each session note (`plan_links_in`), by the
/// fight's name in ASCII lower case (a plan link names its fight in any ASCII case), with the
/// sessions' numbers, smallest first, once each. Made once for each read of the session folder
/// that changed a note (`SessionFolder::planned`), never for a row or a frame: a row looks its
/// name up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlannedIn {
    by_name: std::collections::HashMap<String, Vec<u32>>,
}

impl PlannedIn {
    /// From each session's number and the names its plan links.
    pub fn new<'a>(sessions: impl IntoIterator<Item = (u32, &'a [String])>) -> Self {
        let mut by_name: std::collections::HashMap<String, Vec<u32>> =
            std::collections::HashMap::new();
        for (number, names) in sessions {
            for name in names {
                by_name
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(number);
            }
        }
        for numbers in by_name.values_mut() {
            numbers.sort_unstable();
            numbers.dedup();
        }
        Self { by_name }
    }

    /// The numbers of the sessions whose plan links the fight `name`.
    pub fn of(&self, name: &str) -> &[u32] {
        self.by_name
            .get(&name.to_ascii_lowercase())
            .map_or(&[], Vec::as_slice)
    }

    /// `Planned in Session 4`, `Planned in Sessions 4 and 7`, `Planned in Sessions 4, 7, 9
    /// and 2 more`; `None` when no plan links the fight.
    pub fn words(&self, name: &str) -> Option<String> {
        const NAMED: usize = 3;
        let numbers = self.of(name);
        let list =
            |numbers: &[u32]| -> Vec<String> { numbers.iter().map(u32::to_string).collect() };
        match numbers {
            [] => None,
            [one] => Some(format!("Planned in Session {one}")),
            _ if numbers.len() <= NAMED => {
                let (last, first) = numbers.split_last()?;
                Some(format!(
                    "Planned in Sessions {} and {last}",
                    list(first).join(", ")
                ))
            }
            _ => Some(format!(
                "Planned in Sessions {} and {} more",
                list(&numbers[..NAMED]).join(", "),
                numbers.len() - NAMED
            )),
        }
    }
}

/// One encounter note, as the page lists it.
pub struct Template {
    pub path: String,
    pub id: Uuid,
    pub name: String,
    /// Its roster's summary, worked out in memory from its saved setup (never written).
    pub summary: Option<Roster>,
    /// How hard its saved roster is for the party. Shown only while it is ready to run.
    pub difficulty: crate::difficulty::Difficulty,
    /// It stays in Ready while a run is unfinished, with Start fight blocked.
    pub repeatable: bool,
    /// A print of the text this row was drawn from (the page's read, or the text its own save
    /// wrote). Remove checks the file against it, never against a read at the click.
    pub seen: Option<splat_campaign::file_batch::Print>,
}

/// Why Start fight waits for an encounter's roster.
pub const NO_PARTICIPANTS: &str = "Add participants first.";

impl Template {
    /// Why Start fight waits for this encounter's roster: it has no participant. Read from the
    /// roster's count, never from its words, which leave out a side that counts for neither.
    pub fn start_blocked(&self) -> Option<&'static str> {
        self.summary
            .as_ref()
            .is_none_or(|roster| roster.participants == 0)
            .then_some(NO_PARTICIPANTS)
    }
}

/// G118: an encounter's roster summary as the list holds it. The typed parts go to its
/// difficulty line (so a member the summary shows is not named again after `XP not known`); the
/// same parts as words are its hover and the plan's text. Built once, where the template is
/// built from its setup; nothing of it is read from or written to a file.
pub struct Roster {
    pub parts: crate::difficulty::Summary,
    pub words: String,
    /// How many rows the roster has, on any side: what Start fight asks.
    pub participants: usize,
    /// The row's hover: the words, then the difficulty's form (`… · XP not known`).
    pub hover: String,
    /// The Ready row's and the plan's kept lines are keyed by it (ruling M6): a new revision
    /// for each build with its parts and the fight's difficulty, so a rebuilt roster (a new
    /// read, another party) is fitted again, and an unchanged frame never is.
    pub revision: splat_design::ownership::Revision,
}

impl Roster {
    pub fn new(
        parts: crate::difficulty::Summary,
        participants: usize,
        difficulty: &crate::difficulty::Difficulty,
    ) -> Self {
        let words = parts.text();
        Self {
            participants,
            hover: match difficulty.form() {
                Some(form) if !words.is_empty() => format!("{words} · {form}"),
                _ => words.clone(),
            },
            words,
            // A roster is built whole and never changed after: its build is its one revision.
            revision: splat_design::ownership::Revised::new(()).revision(),
            parts,
        }
    }
}

/// The encounter notes the page lists, in its order (by name, in any case), with where they are
/// by id, by name and by file, and a search of their names (issue #1048). The rows are private:
/// a walk of them goes through [`Templates::iter`], which counts each row
/// (`walks::rows_walked`), and a run's encounter is a look-up.
pub struct Templates {
    rows: Vec<Template>,
    /// The first row with each id: two files can hold one id (a sync conflict's copy).
    by_id: std::collections::HashMap<Uuid, usize>,
    /// The row with each name; `None` when two rows have it.
    by_name: std::collections::HashMap<String, Option<usize>>,
    /// The row of each file.
    by_path: std::collections::HashMap<String, usize>,
    /// The names' words, kept across saves ([`NameSearch`]).
    names: NameSearch,
    /// This build of the rows: a kept search of them is good while it is the same.
    revision: splat_design::ownership::Revision,
}

#[cfg(test)]
thread_local! {
    /// How many names the name search lowered and indexed: a test counts the work.
    static NAMES_INDEXED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn indexed(count: usize) {
    #[cfg(test)]
    NAMES_INDEXED.with(|indexed| indexed.set(indexed.get() + count));
    let _ = count;
}

/// A search of the rows' names that a save keeps. A read of the rows indexes every name once
/// (`index`, by the file of each of its entries). A save that keeps a row's name changes nothing
/// here; one that gives a row a new name, or adds one, puts that one row beside the index
/// (`since`) and leaves its old entry out (`stale`), so a save costs O(1) here. A search reads
/// the index and tests the few rows saved since one by one. The next read builds it whole.
#[derive(Default)]
struct NameSearch {
    /// The names as the read found them, by their entries.
    index: splat_content::matching::NameList,
    /// Each entry's file.
    files: Vec<Box<str>>,
    /// The entry of each file.
    entries: std::collections::HashMap<Box<str>, u32>,
    /// Entries whose row has another name now.
    stale: std::collections::HashSet<u32>,
    /// Rows given a new name, or added, since the read: each file's name in lower case.
    since: std::collections::HashMap<Box<str>, Box<str>>,
}

impl NameSearch {
    fn new(rows: &[Template]) -> Self {
        indexed(rows.len());
        let files: Vec<Box<str>> = rows.iter().map(|row| row.path.as_str().into()).collect();
        let entries = files
            .iter()
            .enumerate()
            .map(|(at, file)| {
                (
                    file.clone(),
                    u32::try_from(at).expect("fewer than 2^32 rows"),
                )
            })
            .collect();
        Self {
            index: splat_content::matching::NameList::new(rows.iter().map(|row| row.name.as_str())),
            files,
            entries,
            stale: std::collections::HashSet::new(),
            since: std::collections::HashMap::new(),
        }
    }

    /// The row of `file` is saved with `name`; `old` is its name before, if it was a row.
    fn saved(&mut self, file: &str, old: Option<&str>, name: &str) {
        if old.is_some_and(|old| old.to_lowercase() == name.to_lowercase()) {
            return;
        }
        indexed(1);
        if let Some(&entry) = self.entries.get(file) {
            self.stale.insert(entry);
        }
        self.since.insert(file.into(), name.to_lowercase().into());
    }

    /// The files whose names hold `words` (lower case, not empty).
    fn files_holding<'a>(&'a self, words: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        let found = self.index.holding(words);
        (0..found.len())
            .filter_map(move |row| found.at(row))
            .filter(|&entry| !self.stale.contains(&(entry as u32)))
            .map(|entry| &*self.files[entry])
            .chain(
                self.since
                    .iter()
                    .filter(move |(_, name)| name.contains(words))
                    .map(|(file, _)| &**file),
            )
    }
}

/// The rows a name search found: places in the page's order, ascending. Cheap to clone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    every: usize,
    /// None: every row.
    kept: Option<std::sync::Arc<[u32]>>,
}

impl Held {
    pub fn len(&self) -> usize {
        self.kept.as_ref().map_or(self.every, |kept| kept.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The place in the page's order of found row `row`.
    pub fn at(&self, row: usize) -> Option<usize> {
        match &self.kept {
            None => (row < self.every).then_some(row),
            Some(kept) => kept.get(row).map(|&at| at as usize),
        }
    }

    /// The found row that is the place `place`: a binary search.
    pub fn row_of(&self, place: usize) -> Option<usize> {
        match &self.kept {
            None => (place < self.every).then_some(place),
            Some(kept) => kept.binary_search(&(place as u32)).ok(),
        }
    }
}

impl Default for Templates {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Templates {
    pub fn new(rows: Vec<Template>) -> Self {
        Self::with_names(rows, None)
    }

    /// The rows in the page's order with their look-ups; the name search kept from before a
    /// save, or a new one.
    fn with_names(mut rows: Vec<Template>, names: Option<NameSearch>) -> Self {
        rows.sort_by_key(|template| template.name.to_lowercase());
        crate::walks::walked(rows.len());
        let mut by_id = std::collections::HashMap::new();
        let mut by_name = std::collections::HashMap::new();
        let mut by_path = std::collections::HashMap::new();
        for (at, template) in rows.iter().enumerate() {
            by_id.entry(template.id).or_insert(at);
            by_name
                .entry(template.name.clone())
                .and_modify(|only: &mut Option<usize>| *only = None)
                .or_insert(Some(at));
            by_path.insert(template.path.clone(), at);
        }
        let names = names.unwrap_or_else(|| NameSearch::new(&rows));
        Self {
            rows,
            by_id,
            by_name,
            by_path,
            names,
            revision: splat_design::ownership::Revised::new(()).revision(),
        }
    }

    /// This build of the rows: it changes whenever they can.
    pub fn revision(&self) -> splat_design::ownership::Revision {
        self.revision
    }

    /// The rows whose names hold `words` (in lower case; empty: every row), in the page's
    /// order: an index read, and a test of each row saved with a new name since the read.
    pub fn holding(&self, words: &str) -> Held {
        if words.is_empty() {
            return Held {
                every: self.rows.len(),
                kept: None,
            };
        }
        let mut kept: Vec<u32> = self
            .names
            .files_holding(words)
            .filter_map(|file| self.by_path.get(file))
            .filter_map(|&at| u32::try_from(at).ok())
            .collect();
        kept.sort_unstable();
        kept.dedup();
        Held {
            every: self.rows.len(),
            kept: Some(kept.into()),
        }
    }

    /// The place of the first row with the id `id`.
    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    /// How many rows have the name `name` (2 for two or more).
    pub fn named_count(&self, name: &str) -> usize {
        match self.by_name.get(name) {
            None => 0,
            Some(Some(_)) => 1,
            Some(None) => 2,
        }
    }

    /// Every row, in the page's order: a walk, and each row it passes is counted.
    pub fn iter(&self) -> impl Iterator<Item = &Template> + '_ {
        self.rows.iter().inspect(|_| crate::walks::walked(1))
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The rows, in the page's order, without their index.
    pub fn into_rows(self) -> Vec<Template> {
        self.rows
    }

    /// `template` in place of the row of its file, or added, in the page's order.
    /// The name search keeps its index: a save that keeps the name changes nothing in it.
    pub fn put(&mut self, template: Template) {
        let old = self
            .by_path
            .get(&template.path)
            .map(|&at| self.rows[at].name.as_str());
        let mut names = std::mem::take(&mut self.names);
        names.saved(&template.path, old, &template.name);
        let mut rows = std::mem::take(&mut self.rows);
        rows.retain(|row| row.path != template.path);
        rows.push(template);
        *self = Self::with_names(rows, Some(names));
    }

    /// The template a run came from. A save with no record of it matches by name, but only
    /// when one template has that name: entries can share a name, and a wrong match would hide
    /// one.
    pub fn of(&self, run: &SavedRunInfo) -> Option<&Template> {
        match run.source {
            Some(source) => self.first_with_id(source),
            None => self.named_once(crate::saved_runs::saved_name(&run.encounter)),
        }
    }

    /// The first row with the id `id`.
    pub fn first_with_id(&self, id: Uuid) -> Option<&Template> {
        self.at(self.by_id.get(&id).copied())
    }

    /// The row named `name`, while no other row has that name.
    pub fn named_once(&self, name: &str) -> Option<&Template> {
        self.at(self.by_name.get(name).copied().flatten())
    }

    fn at(&self, at: Option<usize>) -> Option<&Template> {
        let template = &self.rows[at?];
        crate::walks::walked(1);
        Some(template)
    }
}

/// One row by its place in the page's order: no walk.
impl std::ops::Index<usize> for Templates {
    type Output = Template;
    fn index(&self, at: usize) -> &Template {
        &self.rows[at]
    }
}

impl<'a> IntoIterator for &'a Templates {
    type Item = &'a Template;
    type IntoIter = Box<dyn Iterator<Item = &'a Template> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

/// Read the state from old and current run labels without exposing round zero.
pub fn run_state_word(run: &SavedRunInfo, paused: bool) -> String {
    let round = run
        .label
        .split(" · ")
        .find_map(|part| part.strip_prefix("Round "))
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let state = if run.standing == crate::encounter_run::Standing::Ended {
        if round == 0 {
            "Ended · Setup".to_owned()
        } else {
            format!("Ended · Round {round}")
        }
    } else if round == 0 {
        "Setup".to_owned()
    } else {
        format!("Round {round}")
    };
    if paused && run.standing == crate::encounter_run::Standing::Unfinished {
        format!("{state} · Paused")
    } else {
        state
    }
}

#[cfg(test)]
mod tests {
    use super::{NAMES_INDEXED, Template, Templates};
    use uuid::Uuid;

    fn template(path: &str, name: &str) -> Template {
        Template {
            path: path.to_owned(),
            id: Uuid::new_v4(),
            name: name.to_owned(),
            summary: None,
            difficulty: Default::default(),
            repeatable: false,
            seen: None,
        }
    }

    fn indexed() -> usize {
        NAMES_INDEXED.with(std::cell::Cell::get)
    }

    /// A read indexes every name once; a save of one encounter indexes at most that one name,
    /// whatever the count: none when it keeps its name (a roster change), one when it takes a
    /// new name or is new. The search then finds each row by its name now, and no row by a name
    /// it left.
    #[test]
    fn a_save_indexes_only_the_name_it_changed() {
        let mut work = Vec::new();
        for count in [5_000, 10_000] {
            let mut templates = Templates::new(
                (0..count)
                    .map(|n| template(&format!("Encounters/Fight {n}.md"), &format!("Fight {n}")))
                    .collect(),
            );
            let keep = &templates[7];
            let kept_name = keep.name.clone();
            let mut roster = template(&keep.path, &keep.name);
            roster.id = keep.id;
            roster.repeatable = true;
            let start = indexed();
            templates.put(roster);
            let kept = indexed() - start;
            let mut renamed = template("Encounters/Fight 12.md", "Bridge Ambush");
            renamed.id = Uuid::new_v4();
            templates.put(renamed);
            templates.put(template("Encounters/Shrine.md", "Shrine of Cinders"));
            let changed = indexed() - start - kept;
            work.push((kept, changed));
            let found = |words: &str| {
                let held = templates.holding(words);
                (0..held.len())
                    .map(|row| templates[held.at(row).unwrap()].name.clone())
                    .collect::<Vec<_>>()
            };
            assert_eq!(found("bridge"), ["Bridge Ambush"]);
            assert_eq!(found("shrine"), ["Shrine of Cinders"]);
            assert!(
                !found("fight 12").contains(&"Bridge Ambush".to_owned()),
                "the renamed row is not found by the name it left"
            );
            assert!(
                found(&kept_name.to_lowercase()).contains(&kept_name),
                "a roster save keeps the row found"
            );
            let held = templates.holding("fight 99");
            assert!(
                (1..held.len()).all(|row| held.at(row - 1) < held.at(row)),
                "the rows are in the page's order"
            );
        }
        assert_eq!(
            work,
            [(0, 2), (0, 2)],
            "the index work of the saves: {work:?}"
        );
    }
}
