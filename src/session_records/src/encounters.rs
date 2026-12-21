//! The encounter notes of a campaign, and the names by which a session plan links them.
use crate::difficulty::{Difficulty, Summary};
use crate::encounter_run::SavedRunInfo;
use splat_content::content::links::fold;
use splat_content::matching::KeyedNames;
use splat_design::design::resolved::Resolved;
use splat_design::ownership::{Revised, Revision};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// The group IDs in tonight's note.
pub type PlannedGroups = Revised<Arc<HashSet<Uuid>>>;

/// A link to a campaign file by its path, with the name as its label.
pub fn file_link(path: &str, name: &str) -> Result<String, String> {
    if path.contains(['#', '|', '[', ']', '\n', '\r']) {
        return Err(format!(
            "A link to {name} would not lead to {path}. Move or rename the file without # | [ ], then add it."
        ));
    }
    let target = path.strip_suffix(".md").unwrap_or(path);
    let words = name.split(|c: char| c.is_whitespace() || matches!(c, '|' | '[' | ']'));
    let label: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    Ok(format!("[[{target}|{}]]", label.join(" ")))
}

/// One encounter, as a session's plan offers it.
pub struct PlanFight {
    /// Its unfinished run.
    pub saved: Option<SavedRunInfo>,
    pub id: Uuid,
    pub name: String,
    pub path: String,
    pub summary: Summary,
    /// The roster's revision.
    pub revision: Option<Revision>,
    pub difficulty: Difficulty,
}

impl PlanFight {
    /// A plan row for an encounter whose roster and saved run are unknown.
    pub fn unprepared(id: Uuid, name: String, path: String) -> Self {
        Self {
            id,
            name,
            path,
            saved: None,
            summary: Default::default(),
            revision: None,
            difficulty: Default::default(),
        }
    }
}

/// The place of the first fight with each saved run.
pub fn fight_of_run(fights: &[PlanFight]) -> HashMap<Uuid, usize> {
    let mut by_run = HashMap::new();
    for (at, fight) in fights.iter().enumerate() {
        if let Some(run) = fight.saved.as_ref().and_then(|saved| saved.id) {
            by_run.entry(run).or_insert(at);
        }
    }
    by_run
}

/// The links of a plan line, as the fight rule reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanForm {
    /// A line with no box: every name it links.
    Links(Vec<String>),
    /// A task line: the link that its words start with, and every name it links.
    Task {
        lead: Option<String>,
        links: Vec<String>,
    },
}

impl PlanForm {
    /// Whether the line is a fight line: a list line that links a fight or a group, or a task
    /// line that starts with one. `- [ ] Warn [[Hobb]] of the [[Bridge Ambush]]` is a scene.
    pub fn is_fight_line(&self, known: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Links(names) => names.iter().any(|name| known(name)),
            Self::Task { lead, .. } => lead.as_deref().is_some_and(known),
        }
    }

    /// Whether the line can be a fight line for some fights.
    pub fn may_plan(&self) -> bool {
        match self {
            Self::Links(names) => !names.is_empty(),
            Self::Task { lead, .. } => lead.is_some(),
        }
    }

    fn links(&self) -> impl Iterator<Item = &String> {
        let (lead, links) = match self {
            Self::Links(names) => (None, names),
            Self::Task { lead, links } => (lead.as_ref(), links),
        };
        lead.into_iter().chain(links)
    }

    /// Whether the line plans the fight with the bare path `fight`.
    fn plans(&self, fight: &str, names: &PlanNames) -> bool {
        self.links().any(|name| bare_path(name) == fight)
            && match self {
                Self::Links(_) => true,
                Self::Task { lead, .. } => lead
                    .as_ref()
                    .is_some_and(|lead| bare_path(lead) == fight || names.knows(lead)),
            }
    }
}

/// What a plan link names, by its place in the lists that `PlanNames` was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlanTarget {
    Fight(usize),
    Group(usize),
}

impl PlanTarget {
    fn is_group(self) -> bool {
        matches!(self, Self::Group(_))
    }
}

/// `Encounters/Bridge Ambush.md#Notes` as `encounters/bridge ambush`.
fn bare_path(target: &str) -> String {
    let target = target.split('#').next().unwrap_or(target).trim();
    fold(target.strip_suffix(".md").unwrap_or(target))
}

/// The fights and the groups by the names, the paths and the ids that a link can hold.
#[derive(Default)]
pub struct PlanNames {
    /// Each file's name, path and id: the fights, then the groups.
    files: Vec<(PlanTarget, String, String, Uuid)>,
    fights: usize,
    by_name: HashMap<String, Vec<usize>>,
    by_id: HashMap<Uuid, Vec<usize>>,
}

impl PlanNames {
    /// From the name, the path and the id of each fight and of each group.
    pub fn new<'a>(
        fights: impl Iterator<Item = (&'a str, &'a str, Uuid)>,
        groups: impl Iterator<Item = (&'a str, &'a str, Uuid)>,
    ) -> Self {
        let mut all = Self::default();
        let fights = fights.enumerate();
        let fights = fights.map(|(at, file)| (PlanTarget::Fight(at), file));
        let groups = groups.enumerate();
        let groups = groups.map(|(at, file)| (PlanTarget::Group(at), file));
        for (at, (target, (name, path, id))) in fights.chain(groups).enumerate() {
            let stem = path.strip_suffix(".md").and_then(|p| p.rsplit('/').next());
            let bare = (!path.contains('#')).then(|| bare_path(path));
            let keys = [Some(fold(name)), stem.map(fold), bare];
            for key in keys.into_iter().flatten() {
                all.by_name.entry(key).or_default().push(at);
            }
            all.by_id.entry(id).or_default().push(at);
            all.fights += usize::from(!target.is_group());
            let file = (target, name.to_owned(), path.to_owned(), id);
            all.files.push(file);
        }
        all
    }

    /// The places of the files that the link target `name` names, by name, path or id, with each
    /// copy that shares an id with one of them.
    fn named(&self, name: &str) -> BTreeSet<usize> {
        let name = name.split('#').next().unwrap_or(name).trim();
        if let Ok(id) = Uuid::parse_str(name) {
            return self.by_id.get(&id).into_iter().flatten().copied().collect();
        }
        let keys = [fold(name), bare_path(name)];
        let found = keys.iter().filter_map(|key| self.by_name.get(key));
        let copies = |&at: &usize| {
            let (target, _, _, id) = &self.files[at];
            let same = |other: &usize| self.files[*other].0.is_group() == target.is_group();
            self.by_id[id].iter().copied().filter(same)
        };
        found.flatten().flat_map(copies).collect()
    }

    /// The name and the path of a target.
    pub fn file(&self, target: PlanTarget) -> (&str, &str) {
        let file = match target {
            PlanTarget::Fight(at) => &self.files[at],
            PlanTarget::Group(at) => &self.files[self.fights + at],
        };
        (&file.1, &file.2)
    }

    /// The target of a picked row, while its file still has that id.
    pub fn picked(&self, group: bool, id: Uuid, path: &str) -> Option<PlanTarget> {
        let mut copies = self.by_id.get(&id)?.iter().map(|&at| &self.files[at]);
        let own = copies.find(|file| file.0.is_group() == group && file.2 == path)?;
        Some(own.0)
    }

    pub fn has_fight(&self, name: &str) -> bool {
        let named = self.named(name);
        named.iter().any(|&at| !self.files[at].0.is_group())
    }

    /// Whether the link target names a fight or a group: a fight line's `known`.
    pub fn knows(&self, name: &str) -> bool {
        !self.named(name).is_empty()
    }

    /// Everything the link target names. A name that two files share names neither.
    pub fn resolve(&self, name: &str) -> Resolved<PlanTarget> {
        let named = self.named(name).into_iter();
        Resolved::from_matches(named.map(|at| self.files[at].0))
    }

    /// The fight with this id, when one file holds it.
    pub fn run_fight(&self, id: Uuid) -> Option<usize> {
        let mut fights = self.by_id.get(&id)?.iter().filter_map(|&at| {
            let PlanTarget::Fight(at) = self.files[at].0 else {
                return None;
            };
            Some(at)
        });
        fights.next().filter(|_| fights.next().is_none())
    }

    /// The id of the fight that every match is a copy of.
    pub fn occurrence_id(&self, found: &Resolved<PlanTarget>) -> Option<Uuid> {
        let matches = match found {
            Resolved::One(target) => std::slice::from_ref(target),
            Resolved::Many(items) => items.as_slice(),
            Resolved::None => return None,
        };
        let id = |target: &PlanTarget| match target {
            PlanTarget::Fight(at) => Some(self.files[*at].3),
            PlanTarget::Group(_) => None,
        };
        let first = id(matches.first()?)?;
        matches
            .iter()
            .all(|target| id(target) == Some(first))
            .then_some(first)
    }

    fn one(&self, name: &str, group: bool) -> Option<Uuid> {
        let named = self.named(name);
        let file = &self.files[*named.first()?];
        (named.len() == 1 && file.0.is_group() == group).then_some(file.3)
    }

    /// The group that `target` names, when it names exactly one file.
    pub fn one_group(&self, target: &str) -> Option<Uuid> {
        self.one(target, true)
    }
}

#[derive(Clone, Debug)]
struct PlanSource {
    number: u32,
    file: PathBuf,
    forms: Arc<[PlanForm]>,
}

/// Which sessions plan each fight: the plan lines of each session note, by the names they link.
#[derive(Clone, Debug, Default)]
pub struct PlannedIn {
    notes: HashMap<Uuid, PlanSource>,
    by_name: HashMap<String, HashSet<Uuid>>,
}

impl PlannedIn {
    /// Note `note` (session `number`) holds the lines `forms` now. Whether that changed anything.
    pub fn put(&mut self, note: Uuid, number: u32, file: &Path, forms: Arc<[PlanForm]>) -> bool {
        let same =
            |was: &PlanSource| was.number == number && was.file == file && was.forms == forms;
        if self.notes.get(&note).is_some_and(same) {
            return false;
        }
        self.take_out(note);
        for name in forms.iter().flat_map(PlanForm::links) {
            self.by_name
                .entry(bare_path(name))
                .or_default()
                .insert(note);
        }
        let file = file.to_owned();
        self.notes.insert(
            note,
            PlanSource {
                number,
                file,
                forms,
            },
        );
        true
    }

    /// Keep only the notes `keep` says yes to. Whether any went.
    pub fn keep_only(&mut self, keep: impl Fn(&Uuid) -> bool) -> bool {
        let gone: Vec<Uuid> = self.notes.keys().filter(|id| !keep(id)).copied().collect();
        gone.iter().for_each(|note| self.take_out(*note));
        !gone.is_empty()
    }

    /// Whether any note was kept.
    pub fn clear(&mut self) -> bool {
        !std::mem::take(self).notes.is_empty()
    }

    fn take_out(&mut self, note: Uuid) {
        let forms = self.notes.remove(&note).map(|source| source.forms);
        for name in forms
            .iter()
            .flat_map(|forms| forms.iter())
            .flat_map(PlanForm::links)
        {
            let name = bare_path(name);
            if let Some(notes) = self.by_name.get_mut(&name) {
                notes.remove(&note);
                if notes.is_empty() {
                    self.by_name.remove(&name);
                }
            }
        }
    }

    /// `Planned in Sessions 4, 7, 9 and 2 more`, and each session with its label. A link counts
    /// only where it names this one fight.
    pub fn links_of(
        &self,
        fight: Uuid,
        name: &str,
        path: &str,
        names: &PlanNames,
    ) -> (Option<String>, Vec<(String, Uuid)>) {
        let stem = path.rsplit('/').next().unwrap_or(path);
        let id = fight.to_string();
        let targets = [name, path, stem.trim_end_matches(".md"), &id].into_iter();
        let mut links = BTreeSet::new();
        for target in targets.filter(|target| names.one(target, false) == Some(fight)) {
            let target = bare_path(target);
            for note in self.by_name.get(&target).into_iter().flatten() {
                let source = &self.notes[note];
                if source.forms.iter().any(|form| form.plans(&target, names)) {
                    links.insert((source.number, *note));
                }
            }
        }
        let links: Vec<_> = links.into_iter().collect();
        let mut numbers = Vec::new();
        let mut sessions = Vec::with_capacity(links.len());
        for same in links.chunk_by(|a, b| a.0 == b.0) {
            let number = same[0].0;
            numbers.push(number.to_string());
            for (_, id) in same {
                let label = match same.len() {
                    1 => format!("Session {number}"),
                    _ => format!("Session {number} · {}", self.notes[id].file.display()),
                };
                sessions.push((label, *id));
            }
        }
        let words = match numbers.as_slice() {
            [] => None,
            _ if numbers.len() < sessions.len() => {
                Some(format!("Planned in {} sessions", sessions.len()))
            }
            [one] => Some(format!("Planned in Session {one}")),
            [first @ .., last] if first.len() < 3 => Some(format!(
                "Planned in Sessions {} and {last}",
                first.join(", ")
            )),
            [a, b, c, more @ ..] => Some(format!(
                "Planned in Sessions {a}, {b}, {c} and {} more",
                more.len()
            )),
            _ => None,
        };
        (words, sessions)
    }
}

/// One encounter note, as the page lists it.
pub struct Template {
    pub path: String,
    pub id: Uuid,
    pub name: String,
    pub summary: Option<Roster>,
    /// How hard its saved roster is for the party.
    pub difficulty: Difficulty,
    /// It stays in Ready while a run is unfinished, with Start fight blocked.
    pub repeatable: bool,
    /// A print of the text this row was drawn from: Remove takes only that file.
    pub seen: Option<splat_campaign::file_batch::Print>,
}

impl Template {
    /// Why Start fight waits for this encounter's roster.
    pub fn start_blocked(&self) -> Option<&'static str> {
        let empty = |roster: &Roster| roster.participants == 0;
        let empty = self.summary.as_ref().is_none_or(empty);
        empty.then_some("Add participants first.")
    }
}

/// An encounter's roster as the list shows it.
pub struct Roster {
    pub parts: Summary,
    pub words: String,
    /// How many rows the roster has, on any side.
    pub participants: usize,
    /// The words, then the difficulty's form (`… · XP not known`).
    pub hover: String,
    pub revision: Revision,
}

impl Roster {
    pub fn new(parts: Summary, participants: usize, difficulty: &Difficulty) -> Self {
        let words = parts.ledger_text();
        Self {
            participants,
            hover: match difficulty.form() {
                Some(form) if !words.is_empty() => format!("{words} · {form}"),
                _ => words.clone(),
            },
            words,
            revision: Revised::new(()).revision(),
            parts,
        }
    }
}

/// The rows a name search found, by their places in the page's order. Cheap to clone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held(Arc<[usize]>);

impl Held {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The place of found row `row`.
    pub fn at(&self, row: usize) -> Option<usize> {
        self.0.get(row).copied()
    }

    /// The found row at `place`.
    pub fn row_of(&self, place: usize) -> Option<usize> {
        self.0.binary_search(&place).ok()
    }
}

/// The encounter notes the page lists, by name in any case, with their look-ups.
pub struct Templates {
    rows: Vec<Template>,
    /// The first row with each id: two files can hold one id.
    by_id: HashMap<Uuid, usize>,
    name_counts: HashMap<String, usize>,
    by_path: HashMap<String, usize>,
    /// The search of the names, by each row's file. A save changes its own entry.
    names: KeyedNames<Box<str>>,
    revision: Revision,
}

impl Default for Templates {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Templates {
    pub fn new(rows: Vec<Template>) -> Self {
        let names = rows
            .iter()
            .map(|row| (row.path.as_str().into(), row.name.as_str()));
        let names = KeyedNames::new(names);
        Self::with_names(rows, names)
    }

    fn with_names(mut rows: Vec<Template>, names: KeyedNames<Box<str>>) -> Self {
        rows.sort_by_key(|template| template.name.to_lowercase());
        let (mut by_id, mut by_path) = (HashMap::new(), HashMap::new());
        let mut name_counts = HashMap::new();
        for (at, template) in rows.iter().enumerate() {
            by_id.entry(template.id).or_insert(at);
            by_path.insert(template.path.clone(), at);
            *name_counts.entry(template.name.clone()).or_default() += 1;
        }
        Self {
            rows,
            by_id,
            name_counts,
            by_path,
            names,
            revision: Revised::new(()).revision(),
        }
    }

    /// It changes whenever the rows can.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// The rows whose names hold `words` (in lower case).
    pub fn holding(&self, words: &str) -> Held {
        if words.is_empty() {
            return Held((0..self.rows.len()).collect());
        }
        let files = self.names.holding(words);
        let found: BTreeSet<_> = files.filter_map(|file| self.by_path.get(&**file)).collect();
        Held(found.into_iter().copied().collect())
    }

    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    pub fn named_count(&self, name: &str) -> usize {
        self.name_counts.get(name).copied().unwrap_or(0)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Template> {
        self.rows.iter()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn into_rows(self) -> Vec<Template> {
        self.rows
    }

    /// `template` in place of the row of its file, or added.
    pub fn put(&mut self, template: Template) {
        let Self {
            mut rows,
            mut names,
            ..
        } = std::mem::take(self);
        names.put(template.path.as_str().into(), &template.name);
        rows.retain(|row| row.path != template.path);
        rows.push(template);
        *self = Self::with_names(rows, names);
    }

    /// The template a run came from.
    pub fn of(&self, run: &SavedRunInfo) -> Option<&Template> {
        self.first_with_id(run.source)
    }

    pub fn first_with_id(&self, id: Uuid) -> Option<&Template> {
        Some(&self.rows[self.place_of(id)?])
    }
}

impl std::ops::Index<usize> for Templates {
    type Output = Template;
    fn index(&self, at: usize) -> &Template {
        &self.rows[at]
    }
}

impl<'a> IntoIterator for &'a Templates {
    type Item = &'a Template;
    type IntoIter = std::slice::Iter<'a, Template>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_name_is_found_and_its_old_name_is_not() {
        let template = |path: &str, name: &str| Template {
            path: path.to_owned(),
            id: Uuid::new_v4(),
            name: name.to_owned(),
            summary: None,
            difficulty: Default::default(),
            repeatable: false,
            seen: None,
        };
        let mut templates = Templates::new(vec![
            template("Encounters/Mill.md", "Mill Fight"),
            template("Encounters/Ford.md", "Ford Fight"),
        ]);
        templates.put(template("Encounters/Mill.md", "Bridge Ambush"));
        templates.put(template("Encounters/Shrine.md", "Shrine Fight"));
        let found = |words: &str| {
            let held = templates.holding(words);
            let rows = (0..held.len()).map(|row| templates[held.at(row).unwrap()].name.clone());
            rows.collect::<Vec<_>>()
        };
        assert_eq!(found("bridge"), ["Bridge Ambush"]);
        assert_eq!(found("mill"), [""; 0]);
        assert_eq!(found("fight"), ["Ford Fight", "Shrine Fight"]);
        assert_eq!(found("").len(), 3);
    }
}
