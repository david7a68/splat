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
/// by id and by name, made with the rows (issue #1048). The rows are private: a walk of them goes
/// through [`Templates::iter`], which counts each row (`walks::rows_walked`), and a run's
/// encounter is a look-up.
#[derive(Default)]
pub struct Templates {
    rows: Vec<Template>,
    /// The first row with each id: two files can hold one id (a sync conflict's copy).
    by_id: std::collections::HashMap<Uuid, usize>,
    /// The row with each name; `None` when two rows have it.
    by_name: std::collections::HashMap<String, Option<usize>>,
}

impl Templates {
    pub fn new(mut rows: Vec<Template>) -> Self {
        rows.sort_by_key(|template| template.name.to_lowercase());
        crate::walks::walked(rows.len());
        let mut by_id = std::collections::HashMap::new();
        let mut by_name = std::collections::HashMap::new();
        for (at, template) in rows.iter().enumerate() {
            by_id.entry(template.id).or_insert(at);
            by_name
                .entry(template.name.clone())
                .and_modify(|only: &mut Option<usize>| *only = None)
                .or_insert(Some(at));
        }
        Self {
            rows,
            by_id,
            by_name,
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
    pub fn put(&mut self, template: Template) {
        let mut rows = std::mem::take(&mut self.rows);
        rows.retain(|row| row.path != template.path);
        rows.push(template);
        *self = Self::new(rows);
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
