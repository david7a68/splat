//! The encounter notes of a campaign, and the names by which a session plan links them.
use crate::difficulty::{Difficulty, Summary};
use crate::encounter_run::SavedRunInfo;
use splat_campaign::and_list;
use splat_content::content::links::fold;
use splat_content::matching::{NameList, shelf::RoaringBitmap};
use splat_content_ui::matching::order::{Order, Ordered};
use splat_design::design::memo::{Revised, Revision};
use splat_design::design::resolved::Resolved;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

pub type PlannedGroups = Revised<Arc<HashSet<Uuid>>>;

/// The file of a fight or a group: a pick names the file the DM saw, not its id or its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AddFile {
    pub id: Uuid,
    pub path: Arc<str>,
}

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

/// A session in play or to come, that a plan can go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextSession {
    pub id: Uuid,
    /// `Session 8`.
    pub words: String,
    pub playing: bool,
}

/// The draft supplies the words on a linked row. Its file still owns the link.
pub struct DraftFight {
    pub name: String,
    pub summary: Summary,
    pub difficulty: Difficulty,
}

pub struct PlanFight {
    pub saved: Option<SavedRunInfo>,
    pub id: Uuid,
    pub name: String,
    pub path: String,
    pub summary: Summary,
    pub revision: Option<Revision>,
    pub difficulty: Difficulty,
}

impl PlanFight {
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

pub fn fight_of_run(fights: &[PlanFight]) -> HashMap<Uuid, usize> {
    let mut by_run = HashMap::new();
    for (at, fight) in fights.iter().enumerate() {
        if let Some(run) = fight.saved.as_ref().and_then(|saved| saved.id) {
            by_run.entry(run).or_insert(at);
        }
    }
    by_run
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanForm {
    Links(Vec<String>),
    Task {
        lead: Option<String>,
        links: Vec<String>,
    },
}

impl PlanForm {
    pub fn is_fight_line(&self, known: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Links(names) => names.iter().any(|name| known(name)),
            Self::Task { lead, .. } => lead.as_deref().is_some_and(known),
        }
    }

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

fn bare_path(target: &str) -> String {
    let target = target.split('#').next().unwrap_or(target).trim();
    fold(target.strip_suffix(".md").unwrap_or(target))
}

#[derive(Default)]
pub struct PlanNames {
    files: Vec<(PlanTarget, String, String, Uuid)>,
    fights: usize,
    by_name: HashMap<String, Vec<usize>>,
    by_path: HashMap<String, Vec<usize>>,
    by_id: HashMap<Uuid, Vec<usize>>,
}

impl PlanNames {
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
            for key in [Some(fold(name)), stem.map(fold)].into_iter().flatten() {
                all.by_name.entry(key).or_default().push(at);
            }
            if !path.contains('#') {
                all.by_path.entry(bare_path(path)).or_default().push(at);
            }
            all.by_id.entry(id).or_default().push(at);
            all.fights += usize::from(!target.is_group());
            let file = (target, name.to_owned(), path.to_owned(), id);
            all.files.push(file);
        }
        all
    }

    fn named(&self, name: &str) -> BTreeSet<usize> {
        let name = name.split('#').next().unwrap_or(name).trim();
        if let Ok(id) = Uuid::parse_str(name) {
            return self.by_id.get(&id).into_iter().flatten().copied().collect();
        }
        let bare = bare_path(name);
        let there = self.by_path.get(&bare);
        let written = name.contains('/') || name.ends_with(".md");
        let names = [fold(name), bare];
        let names = names.iter().filter_map(|key| self.by_name.get(key));
        let names = names.filter(|_| there.is_none() || !written);
        let found = there.into_iter().chain(names);
        let copies = |&at: &usize| {
            let (target, _, _, id) = &self.files[at];
            let same = |other: &usize| self.files[*other].0.is_group() == target.is_group();
            self.by_id[id].iter().copied().filter(same)
        };
        found.flatten().flat_map(copies).collect()
    }

    fn entry(&self, target: PlanTarget) -> &(PlanTarget, String, String, Uuid) {
        match target {
            PlanTarget::Fight(at) => &self.files[at],
            PlanTarget::Group(at) => &self.files[self.fights + at],
        }
    }

    pub fn file(&self, target: PlanTarget) -> (&str, &str) {
        let file = self.entry(target);
        (&file.1, &file.2)
    }

    pub fn add_file(&self, target: PlanTarget) -> AddFile {
        let file = self.entry(target);
        AddFile {
            id: file.3,
            path: file.2.as_str().into(),
        }
    }

    pub fn copies(&self, group: bool, id: Uuid) -> impl Iterator<Item = PlanTarget> + '_ {
        self.by_id
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&at| self.files[at].0)
            .filter(move |target| target.is_group() == group)
    }

    pub fn picked(&self, group: bool, id: Uuid, path: &str) -> Option<PlanTarget> {
        self.copies(group, id)
            .find(|&target| self.file(target).1 == path)
    }

    pub fn has_fight(&self, name: &str) -> bool {
        let named = self.named(name);
        named.iter().any(|&at| !self.files[at].0.is_group())
    }

    pub fn matches_path(&self, name: &str, path: &str) -> bool {
        self.named(name)
            .into_iter()
            .any(|at| self.files[at].2 == path)
    }

    pub fn knows(&self, name: &str) -> bool {
        !self.named(name).is_empty()
    }

    pub fn resolve(&self, name: &str) -> Resolved<PlanTarget> {
        let named = self.named(name).into_iter();
        Resolved::from_matches(named.map(|at| self.files[at].0))
    }

    pub fn run_fight(&self, id: Uuid) -> Option<usize> {
        let copies = self.by_id.get(&id)?.iter();
        let mut fights = copies.filter_map(|&at| match self.files[at].0 {
            PlanTarget::Fight(at) => Some(at),
            PlanTarget::Group(_) => None,
        });
        fights.next().filter(|_| fights.next().is_none())
    }

    pub fn occurrence_id(&self, found: &Resolved<PlanTarget>) -> Option<Uuid> {
        let matches = match found {
            Resolved::One(target) => std::slice::from_ref(target),
            Resolved::Many(items) => items.as_slice(),
            Resolved::None => return None,
        };
        let mut ids = matches.iter().map(|target| match target {
            PlanTarget::Fight(at) => Some(self.files[*at].3),
            PlanTarget::Group(_) => None,
        });
        let first = ids.next()??;
        ids.all(|id| id == Some(first)).then_some(first)
    }

    fn one(&self, name: &str, group: bool) -> Option<Uuid> {
        let named = self.named(name);
        let file = &self.files[*named.first()?];
        (named.len() == 1 && file.0.is_group() == group).then_some(file.3)
    }

    pub fn one_group(&self, target: &str) -> Option<Uuid> {
        self.one(target, true)
    }
}

/// Each way that a plan can write a link to this fight and to no other file.
fn link_words(fight: Uuid, name: &str, path: &str, names: &PlanNames) -> Vec<String> {
    let stem = path.rsplit('/').next().unwrap_or(path);
    let id = fight.to_string();
    let words = [name, path, stem.trim_end_matches(".md"), &id].into_iter();
    let own = words.filter(|words| names.one(words, false) == Some(fight));
    own.map(bare_path).collect()
}

#[derive(Clone, Debug)]
struct PlanSource {
    number: u32,
    file: PathBuf,
    forms: Arc<[PlanForm]>,
}

#[derive(Clone, Debug, Default)]
pub struct PlannedIn {
    notes: HashMap<Uuid, PlanSource>,
    by_name: HashMap<String, HashSet<Uuid>>,
}

impl PlannedIn {
    pub fn put(&mut self, note: Uuid, number: u32, file: &Path, forms: Arc<[PlanForm]>) -> bool {
        let same =
            |was: &PlanSource| was.number == number && was.file == file && was.forms == forms;
        if self.notes.get(&note).is_some_and(same) {
            return false;
        }
        self.take_out(note);
        for name in forms.iter().flat_map(PlanForm::links) {
            let notes = self.by_name.entry(bare_path(name)).or_default();
            notes.insert(note);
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

    /// Whether a plan has a link that says this name.
    pub fn says(&self, name: &str) -> bool {
        self.by_name.contains_key(&bare_path(name))
    }

    pub fn keep_only(&mut self, keep: impl Fn(&Uuid) -> bool) -> bool {
        let gone: Vec<Uuid> = self.notes.keys().filter(|id| !keep(id)).copied().collect();
        gone.iter().for_each(|note| self.take_out(*note));
        !gone.is_empty()
    }

    fn take_out(&mut self, note: Uuid) {
        let Some(source) = self.notes.remove(&note) else {
            return;
        };
        for name in source.forms.iter().flat_map(PlanForm::links) {
            let name = bare_path(name);
            if let Some(notes) = self.by_name.get_mut(&name) {
                notes.remove(&note);
                if notes.is_empty() {
                    self.by_name.remove(&name);
                }
            }
        }
    }

    /// The place of the first line of this fight in the plan of `session`.
    pub fn place_in(
        &self,
        session: Uuid,
        fight: Uuid,
        name: &str,
        path: &str,
        names: &PlanNames,
    ) -> Option<usize> {
        let targets = link_words(fight, name, path, names);
        let mut forms = self.notes.get(&session)?.forms.iter();
        forms.position(|form| targets.iter().any(|target| form.plans(target, names)))
    }

    pub fn links_of(
        &self,
        fight: Uuid,
        name: &str,
        path: &str,
        names: &PlanNames,
    ) -> (Option<String>, Vec<(String, Uuid)>) {
        let mut links = BTreeSet::new();
        for target in link_words(fight, name, path, names) {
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
        let count = numbers.len();
        if count > 3 {
            numbers.splice(3.., [format!("{} more", count - 3)]);
        }
        let words = match count {
            0 => None,
            _ if count < sessions.len() => Some(format!("Planned in {} sessions", sessions.len())),
            1 => Some(format!("Planned in Session {}", numbers[0])),
            _ => Some(format!("Planned in Sessions {}", and_list(&numbers))),
        };
        (words, sessions)
    }
}

pub struct Template {
    pub path: String,
    pub id: Uuid,
    pub name: String,
    pub summary: Option<Roster>,
    pub difficulty: Difficulty,
    pub repeatable: bool,
    pub seen: Option<splat_campaign::file_batch::Print>,
    /// The day of the last change of its file, in days since 1970.
    pub changed: u64,
}

impl Template {
    /// A picker shows a saved title without its outer spaces. Keep the original for file order.
    fn picker_name(&self) -> &str {
        self.name.trim()
    }

    pub fn start_blocked(&self) -> Option<&'static str> {
        let empty = |roster: &Roster| roster.participants == 0;
        let empty = self.summary.as_ref().is_none_or(empty);
        empty.then_some("Add participants first.")
    }
}

pub struct Roster {
    pub parts: Summary,
    pub words: String,
    pub participants: usize,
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

/// File numbers stay with their paths after a save. The display places follow the names.
#[derive(Default)]
struct FileOrder {
    names: NameList,
    order: Order,
    /// From a display place to the encounter and its file number, and back.
    by_place: Vec<(Uuid, u32)>,
    by_number: Vec<usize>,
    by_id: HashMap<Uuid, Vec<usize>>,
}

/// Hide a file while the picker shows its draft under a different name.
#[derive(Default)]
pub struct FileChoices {
    files: Arc<FileOrder>,
    hidden: RoaringBitmap,
}

impl FileChoices {
    pub fn hide(&mut self, id: Uuid) {
        if let Some(places) = self.files.by_id.get(&id) {
            for &place in places {
                self.hidden.insert(self.files.by_place[place].1);
            }
        }
    }

    pub fn holding(&self, words: &str) -> Held {
        let mut matches = RoaringBitmap::from(self.files.names.holding(words));
        matches -= &self.hidden;
        Held {
            files: Arc::clone(&self.files),
            found: self.files.order.select(matches),
        }
    }
}

pub struct Held {
    files: Arc<FileOrder>,
    found: Ordered,
}

impl Held {
    pub fn len(&self) -> usize {
        self.found.len()
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    pub fn at(&self, row: usize) -> Option<usize> {
        self.files
            .by_number
            .get(self.found.get(row)? as usize)
            .copied()
    }

    pub fn row_of(&self, place: usize) -> Option<usize> {
        self.found.row_of(self.files.by_place.get(place)?.1)
    }

    pub fn id(&self, row: usize) -> Option<Uuid> {
        Some(self.files.by_place[self.at(row)?].0)
    }

    pub fn position(&self, id: Uuid) -> Option<usize> {
        self.files
            .by_id
            .get(&id)?
            .iter()
            .find_map(|&place| self.row_of(place))
    }

    pub fn starting(&self, words: &str) -> Option<usize> {
        if words.is_empty() {
            return (!self.is_empty()).then_some(0);
        }
        self.found.first_in(&self.files.names.starting_at(0, words))
    }
}

pub struct Templates {
    rows: Vec<Template>,
    files: Arc<FileOrder>,
    name_counts: HashMap<String, usize>,
    by_path: HashMap<String, u32>,
    revision: Revision,
}

impl Default for Templates {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Templates {
    pub fn new(mut rows: Vec<Template>) -> Self {
        rows.sort_by_cached_key(|template| template.name.to_lowercase());
        let names = NameList::new(rows.iter().map(Template::picker_name));
        let by_path = rows
            .iter()
            .enumerate()
            .map(|(at, row)| (row.path.clone(), at as u32))
            .collect();
        Self::sorted(rows, by_path, names)
    }

    fn sorted(rows: Vec<Template>, by_path: HashMap<String, u32>, names: NameList) -> Self {
        let mut index = FileOrder {
            names,
            by_number: vec![0; rows.len()],
            ..FileOrder::default()
        };
        let mut name_counts = HashMap::new();
        for (place, template) in rows.iter().enumerate() {
            let number = by_path[&template.path];
            index.by_id.entry(template.id).or_default().push(place);
            index.by_place.push((template.id, number));
            index.by_number[number as usize] = place;
            *name_counts.entry(template.name.clone()).or_default() += 1;
        }
        index.order = Order::of(index.by_place.iter().map(|&(_, number)| number));
        Self {
            rows,
            files: Arc::new(index),
            name_counts,
            by_path,
            revision: Revised::new(()).revision(),
        }
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn choices(&self) -> FileChoices {
        FileChoices {
            files: Arc::clone(&self.files),
            hidden: RoaringBitmap::new(),
        }
    }

    pub fn named_count(&self, name: &str) -> usize {
        self.name_counts.get(name).copied().unwrap_or(0)
    }

    pub fn into_rows(self) -> Vec<Template> {
        self.rows
    }

    pub fn put(&mut self, template: Template) {
        let Self {
            mut rows,
            mut by_path,
            files,
            ..
        } = std::mem::take(self);
        let mut names = files.names.clone();
        if let Some(&number) = by_path.get(&template.path) {
            rows.remove(files.by_number[number as usize]);
            names.rename(number as usize, template.picker_name());
        } else {
            by_path.insert(template.path.clone(), names.len() as u32);
            names.push(template.picker_name());
        }
        let lower = template.name.to_lowercase();
        let place = rows.partition_point(|row| row.name.to_lowercase() <= lower);
        rows.insert(place, template);
        *self = Self::sorted(rows, by_path, names);
    }

    pub fn of(&self, run: &SavedRunInfo) -> Option<&Template> {
        self.first_with_id(run.source)
    }

    pub fn first_with_id(&self, id: Uuid) -> Option<&Template> {
        Some(&self.rows[*self.files.by_id.get(&id)?.first()?])
    }
}

impl std::ops::Deref for Templates {
    type Target = [Template];
    fn deref(&self) -> &[Template] {
        &self.rows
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
            changed: 0,
        };
        let mut templates = Templates::new(vec![
            template("Encounters/Mill.md", "Mill Fight"),
            template("Encounters/Ford.md", "Ford Fight"),
        ]);
        use splat_content::matching::{NAMES_INDEXED, NAMES_TESTED};
        NAMES_INDEXED.set(0);
        NAMES_TESTED.set(0);
        templates.put(template("Encounters/Mill.md", "Bridge Ambush"));
        templates.put(template("Encounters/Shrine.md", "Shrine Fight"));
        assert!(
            NAMES_INDEXED.get() <= 2 && NAMES_TESTED.get() <= 2,
            "only the two saved names"
        );
        let found = |words: &str| {
            let held = templates.choices().holding(words);
            let rows = (0..held.len()).map(|row| {
                let place = held.at(row).unwrap();
                assert_eq!(held.row_of(place), Some(row));
                templates[place].name.clone()
            });
            rows.collect::<Vec<_>>()
        };
        assert_eq!(found("bridge"), ["Bridge Ambush"]);
        assert_eq!(found("mill"), [""; 0]);
        assert_eq!(found("fight"), ["Ford Fight", "Shrine Fight"]);
        assert_eq!(found(""), ["Bridge Ambush", "Ford Fight", "Shrine Fight"]);

        // A quoted name can start with spaces. The picker compares the first visible letter
        // before choosing "Any encounter" for the group.
        let first = |templates: &Templates, words: &str| {
            let held = templates.choices().holding(words);
            let row = held
                .starting(words)
                .expect("the start of the displayed name");
            templates[held.at(row).unwrap()].name.clone()
        };
        let mut padded = Templates::new(vec![template("Encounters/Gate.md", "  Amber Gate ")]);
        assert_eq!(first(&padded, "am"), "  Amber Gate ");
        padded.put(template("Encounters/Gate.md", "  Archway"));
        assert_eq!(first(&padded, "ar"), "  Archway");
        padded.put(template("Encounters/Altar.md", "  Altar"));
        assert_eq!(first(&padded, "a"), "  Altar");
    }
}
