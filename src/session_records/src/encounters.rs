use crate::encounter_run::SavedRunInfo;
use splat_content::content::links::fold;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The group IDs in tonight's note. Arrivals shares one version until the note or files change.
pub type PlannedGroups =
    splat_design::ownership::Revised<std::sync::Arc<std::collections::HashSet<Uuid>>>;

/// A campaign file link. Keep the path stable when the display name changes.
pub fn file_link(path: &str, name: &str) -> Result<String, String> {
    if path.contains(['#', '|', '[', ']', '\n', '\r']) {
        return Err(format!(
            "A link to {name} would not lead to {path}. Move or rename the file without # | [ ], then add it."
        ));
    }
    let target = path.strip_suffix(".md").unwrap_or(path);
    let label = name
        .split(|c: char| c.is_whitespace() || matches!(c, '|' | '[' | ']'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(format!("[[{target}|{label}]]"))
}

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

impl PlanFight {
    /// A plan row for an encounter whose roster and saved run are unknown.
    pub fn unprepared(id: Uuid, name: String, path: String) -> Self {
        Self {
            id,
            name,
            path,
            saved: None,
            unsourced: None,
            summary: Default::default(),
            revision: None,
            difficulty: Default::default(),
        }
    }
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

/// A plan line's form, as the plan's fight rule reads it (`PlanForm::is_fight_line`): what a
/// session note holds, before anyone knows the campaign's fights. Made from each plan line
/// (`sessions::PlanEntry::form`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanForm {
    /// A line with no box: every name it links.
    Links(Vec<String>),
    /// A task line (`- [ ] …`): `lead`, the name its words start with when they start with a
    /// link, and every name it links.
    Task {
        lead: Option<String>,
        links: Vec<String>,
    },
}

impl PlanForm {
    /// Whether the line is a fight line, by its own form, never by a link inside its words: a
    /// line with no box lists fights and groups; a task line is a fight line only when it starts
    /// with the link to a planned fight or a saved group (`- [ ] [[Bridge Ambush]] Bring
    /// silver.`). A scene whose words link a fight (`- [ ] Warn [[Hobb]] of the [[Bridge
    /// Ambush]]`) stays a scene. `known` says whether a fight or a group has a linked name. The
    /// ONE rule: the plan's rows, Carry over and the Encounters list ask it.
    pub fn is_fight_line(&self, known: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Links(names) => names.iter().any(|name| known(name)),
            Self::Task { lead, .. } => lead.as_deref().is_some_and(known),
        }
    }

    /// Whether the line can be a fight line for some fights: a list with links, or a task line
    /// that starts with a link. A session's plan index keeps only these.
    pub fn may_plan(&self) -> bool {
        match self {
            Self::Links(names) => !names.is_empty(),
            Self::Task { lead, .. } => lead.is_some(),
        }
    }

    fn links(&self) -> &[String] {
        match self {
            Self::Links(names) | Self::Task { links: names, .. } => names,
        }
    }
}

/// What a plan link names: a fight or a group, by its place in the lists that `PlanNames` was
/// made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlanTarget {
    Fight(usize),
    Group(usize),
}

/// A link's target as a file's path from the campaign's root, in lower case, with no heading
/// and no `.md` (`Encounters/Bridge Ambush.md#Notes` → `encounters/bridge ambush`).
fn bare_path(target: &str) -> String {
    let target = target.split('#').next().unwrap_or(target).trim();
    fold(target.strip_suffix(".md").unwrap_or(target))
}

/// One kind's items by lower-case name, by path and by id: no kind can name one copy of an id
/// that two files claim.
#[derive(Default)]
struct Named {
    names: std::collections::HashMap<String, Vec<usize>>,
    paths: std::collections::HashMap<String, Vec<usize>>,
    ids: std::collections::HashMap<Uuid, Vec<usize>>,
    files: Vec<(String, String, Uuid)>,
}

impl Named {
    fn new<'a>(items: impl Iterator<Item = (&'a str, &'a str, Uuid)>) -> Self {
        let mut named = Self::default();
        for (at, (name, path, id)) in items.enumerate() {
            named.files.push((name.to_owned(), path.to_owned(), id));
            named.names.entry(fold(name)).or_default().push(at);
            if let Some(stem) = path.strip_suffix(".md").and_then(|p| p.rsplit('/').next()) {
                named.paths.entry(fold(stem)).or_default().push(at);
            }
            if !path.contains('#') {
                named.paths.entry(bare_path(path)).or_default().push(at);
            }
            named.ids.entry(id).or_default().push(at);
        }
        named
    }

    /// Every item that the link target `target` names, by its name (in any case) or by its path
    /// from the campaign's root (with or without `.md`, as the link picker writes a link that one
    /// name cannot make sure of), and each item that shares an id with one of them, in their
    /// order.
    fn named(&self, target: &str) -> Vec<usize> {
        let target = target.split('#').next().unwrap_or(target).trim();
        if let Ok(id) = Uuid::parse_str(target) {
            return self.ids.get(&id).cloned().unwrap_or_default();
        }
        let ids: std::collections::HashSet<_> = self
            .names
            .get(&fold(target))
            .into_iter()
            .chain(self.paths.get(&bare_path(target)))
            .flatten()
            .map(|&at| self.files[at].2)
            .collect();
        let mut found: Vec<_> = ids
            .into_iter()
            .flat_map(|id| self.ids[&id].iter().copied())
            .collect();
        found.sort_unstable();
        found
    }
}

/// The one way from a plan line's linked name to what it names (Obsidian links match in any
/// case), over fights and groups at once: every encounter and every group of that name, each with
/// the items that share an id with it (a sync conflict's copy). A name that an encounter and a
/// group share, or two encounters share, is `Many`: it names none. Made once for each change of
/// the lists, so a link costs its own matches. The Session plan and the Encounters list both
/// resolve through it.
#[derive(Default)]
pub struct PlanNames {
    fights: Named,
    groups: Named,
}

impl PlanNames {
    /// From the fights' and the groups' names and ids, in their lists' order.
    /// Each item is its name, its path from the campaign's root, and its id.
    pub fn new<'a>(
        fights: impl Iterator<Item = (&'a str, &'a str, Uuid)>,
        groups: impl Iterator<Item = (&'a str, &'a str, Uuid)>,
    ) -> Self {
        Self {
            fights: Named::new(fights),
            groups: Named::new(groups),
        }
    }

    /// The label and file path for a target resolved against this list.
    pub fn file(&self, target: PlanTarget) -> (&str, &str) {
        let (name, path, _) = match target {
            PlanTarget::Fight(at) => &self.fights.files[at],
            PlanTarget::Group(at) => &self.groups.files[at],
        };
        (name, path)
    }

    /// Check the picker row against the current files, including every copy of the ID.
    pub fn picked(&self, group: bool, id: Uuid, path: &str) -> Option<PlanTarget> {
        let items = if group { &self.groups } else { &self.fights };
        let &at = items
            .ids
            .get(&id)?
            .iter()
            .find(|&&at| items.files[at].1 == path)?;
        Some(if group {
            PlanTarget::Group(at)
        } else {
            PlanTarget::Fight(at)
        })
    }

    /// Whether a target names a fight by ID, path or name.
    pub fn has_fight(&self, name: &str) -> bool {
        !self.fights.named(name).is_empty()
    }

    /// Whether the link target `name` names a fight or a group: a fight line's `known`.
    pub fn knows(&self, name: &str) -> bool {
        self.has_fight(name) || !self.groups.named(name).is_empty()
    }

    /// Everything the link target `name` names, of both kinds.
    pub fn resolve(&self, name: &str) -> splat_design::design::resolved::Resolved<PlanTarget> {
        splat_design::design::resolved::Resolved::from_matches(
            self.fights
                .named(name)
                .into_iter()
                .map(PlanTarget::Fight)
                .chain(self.groups.named(name).into_iter().map(PlanTarget::Group)),
        )
    }

    /// The ID of a played encounter. A run title is plain text, used only without a source.
    pub fn run_id(&self, source: Option<Uuid>, title: &str) -> Option<Uuid> {
        source.or_else(|| {
            let [at] = self.fights.names.get(&fold(title))?.as_slice() else {
                return None;
            };
            Some(self.fights.files[*at].2)
        })
    }

    /// Opening a fight requires one file, even if the ID of a played fight is known.
    pub fn run_fight(&self, source: Option<Uuid>, title: &str) -> Option<usize> {
        let id = self.run_id(source, title)?;
        let [at] = self.fights.ids.get(&id)?.as_slice() else {
            return None;
        };
        Some(*at)
    }

    /// A sync copy may block starting a fight, but every copy still names the same played ID.
    pub fn occurrence_id(
        &self,
        found: &splat_design::design::resolved::Resolved<PlanTarget>,
    ) -> Option<Uuid> {
        use splat_design::design::resolved::Resolved;
        let matches = match found {
            Resolved::One(target) => std::slice::from_ref(target),
            Resolved::Many(items) => items.as_slice(),
            Resolved::None => return None,
        };
        let PlanTarget::Fight(at) = *matches.first()? else {
            return None;
        };
        let id = self.fights.files[at].2;
        matches
            .iter()
            .all(|&target| matches!(target, PlanTarget::Fight(i) if self.fights.files[i].2 == id))
            .then_some(id)
    }

    /// The group for Arrivals, only when the link identifies a single group.
    pub fn one_group(&self, target: &str) -> Option<Uuid> {
        match self.resolve(target).one()? {
            PlanTarget::Group(at) => Some(self.groups.files[*at].2),
            PlanTarget::Fight(_) => None,
        }
    }

    /// The fight `name` names when it names exactly one: its id.
    pub fn one_fight(&self, name: &str) -> Option<Uuid> {
        match self.resolve(name).one()? {
            PlanTarget::Fight(at) => Some(self.fights.files[*at].2),
            PlanTarget::Group(_) => None,
        }
    }
}

type SessionKey = (u32, Uuid);
type SessionCounts<K> = std::collections::HashMap<String, std::collections::BTreeMap<K, usize>>;

#[derive(Clone, Debug)]
struct PlanSource {
    number: u32,
    file: PathBuf,
    forms: std::sync::Arc<[PlanForm]>,
}

/// Which sessions plan each fight, kept for each session note: a note's fight lines
/// (`PlanForm::may_plan`), by the folded names they link. The session folder puts a
/// note's lines when its file changed and takes them out when the note goes (`put`, `keep_only`),
/// so one edited note costs its own lines. A fight's words (`words_of`) resolve its name as the
/// plan does (`PlanNames`): an ambiguous name, or one that names another fight or a group, gives
/// none, and a task line counts only when it starts with the link to a fight or a group.
#[derive(Clone, Debug, Default)]
pub struct PlannedIn {
    /// A relative path distinguishes sessions that share a number.
    notes: std::collections::HashMap<Uuid, PlanSource>,
    /// A name that a list line links, or that a task line starts with: its sessions, with the
    /// count of such lines.
    direct: SessionCounts<SessionKey>,
    /// A name that a task line links after its lead: its sessions and the lead, with the count.
    led: SessionCounts<(SessionKey, String)>,
}

impl PlannedIn {
    /// Note `note` (session `number`) holds the lines `forms` now. Whether that changed anything.
    pub fn put(
        &mut self,
        note: Uuid,
        number: u32,
        file: &Path,
        forms: std::sync::Arc<[PlanForm]>,
    ) -> bool {
        if let Some(was) = self.notes.get_mut(&note)
            && was.number == number
            && was.forms == forms
        {
            if was.file == file {
                return false;
            }
            was.file = file.to_owned();
            return true;
        }
        self.take_out(note);
        self.count((number, note), &forms, 1);
        self.notes.insert(
            note,
            PlanSource {
                number,
                file: file.to_owned(),
                forms,
            },
        );
        true
    }

    /// Keep only the notes `keep` says yes to. Whether any went.
    pub fn keep_only(&mut self, keep: impl Fn(&Uuid) -> bool) -> bool {
        let gone: Vec<Uuid> = self.notes.keys().filter(|id| !keep(id)).copied().collect();
        for note in &gone {
            self.take_out(*note);
        }
        !gone.is_empty()
    }

    /// No note: the folder is gone. Whether any was kept.
    pub fn clear(&mut self) -> bool {
        let had = !self.notes.is_empty();
        *self = Self::default();
        had
    }

    fn take_out(&mut self, note: Uuid) {
        if let Some(source) = self.notes.remove(&note) {
            self.count((source.number, note), &source.forms, -1);
        }
    }

    /// Add (`by` 1) or take out (`by` -1) one note's lines. Each name once per line.
    fn count(&mut self, number: SessionKey, forms: &[PlanForm], by: isize) {
        fn step<K: Ord>(map: &mut std::collections::BTreeMap<K, usize>, key: K, by: isize) {
            let count = map.entry(key).or_default();
            *count = count.saturating_add_signed(by);
            map.retain(|_, count| *count > 0);
        }
        for form in forms {
            let mut seen = std::collections::HashSet::new();
            let lead = match form {
                PlanForm::Task {
                    lead: Some(lead), ..
                } => {
                    let lead = bare_path(lead);
                    seen.insert(lead.clone());
                    step(self.direct.entry(lead.clone()).or_default(), number, by);
                    Some(lead)
                }
                _ => None,
            };
            for name in form.links() {
                let name = bare_path(name);
                if !seen.insert(name.clone()) {
                    continue;
                }
                match &lead {
                    None => step(self.direct.entry(name.clone()).or_default(), number, by),
                    Some(lead) => step(
                        self.led.entry(name.clone()).or_default(),
                        (number, lead.clone()),
                        by,
                    ),
                }
            }
        }
        self.direct.retain(|_, sessions| !sessions.is_empty());
        self.led.retain(|_, sessions| !sessions.is_empty());
    }

    /// Session numbers and identities whose fight lines link `name`:
    /// `known` says whether a fight or a group has a name (a task line's lead must).
    fn sessions_of(
        &self,
        name: &str,
        known: impl Fn(&str) -> bool,
    ) -> impl Iterator<Item = SessionKey> {
        let name = bare_path(name);
        self.direct
            .get(&name)
            .into_iter()
            .flat_map(|sessions| sessions.keys().copied())
            .chain(
                self.led
                    .get(&name)
                    .into_iter()
                    .flatten()
                    .filter(move |((_, lead), _)| known(lead))
                    .map(|((number, _), _)| *number),
            )
    }

    /// `Planned in Session 4`, `Planned in Sessions 4 and 7`, `Planned in Sessions 4, 7, 9 and
    /// 2 more` for the fight `fight` named `name` in the file `path`, linked by either; `None`
    /// when no plan links it. A link counts only where it names this one fight (`PlanNames`):
    /// not where its name names another fight, a group or more than one item.
    pub fn words_of(
        &self,
        fight: Uuid,
        name: &str,
        path: &str,
        names: &PlanNames,
    ) -> Option<String> {
        self.links_of(fight, name, path, names).0
    }

    /// Build the badge and its destinations from the same resolved plan lines.
    pub fn links_of(
        &self,
        fight: Uuid,
        name: &str,
        path: &str,
        names: &PlanNames,
    ) -> (Option<String>, Vec<(String, Uuid)>) {
        let id = fight.to_string();
        let stem = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .trim_end_matches(".md");
        let mut links: Vec<_> = [name, path, stem, &id]
            .into_iter()
            .filter(|target| names.one_fight(target) == Some(fight))
            .flat_map(|target| self.sessions_of(target, |lead| names.knows(lead)))
            .collect();
        links.sort_unstable();
        links.dedup();
        let mut numbers = Vec::with_capacity(links.len());
        let mut destinations = Vec::with_capacity(links.len());
        for group in links.chunk_by(|a, b| a.0 == b.0) {
            let number = group[0].0;
            numbers.push(number);
            for &(_, id) in group {
                let label = if group.len() == 1 {
                    format!("Session {number}")
                } else {
                    format!("Session {number} · {}", self.notes[&id].file.display())
                };
                destinations.push((label, id));
            }
        }
        let words = if numbers.len() == destinations.len() {
            planned_words(&numbers)
        } else {
            Some(format!("Planned in {} sessions", destinations.len()))
        };
        (words, destinations)
    }
}

/// The words for the sessions `numbers` (smallest first).
fn planned_words(numbers: &[u32]) -> Option<String> {
    const NAMED: usize = 3;
    let list = |numbers: &[u32]| -> Vec<String> { numbers.iter().map(u32::to_string).collect() };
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
        let words = parts.ledger_text();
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

/// A search of the rows' names that a save keeps (`KeyedNames`, by each row's file). A read of
/// the rows indexes every name once. A save that keeps a row's name changes nothing here; one
/// that gives a row a new name, or adds one, changes that one entry, so a save costs O(1) here.
/// The next read builds it whole.
#[derive(Default)]
struct NameSearch {
    names: splat_content::matching::KeyedNames<Box<str>>,
}

impl NameSearch {
    fn new(rows: &[Template]) -> Self {
        indexed(rows.len());
        Self {
            names: splat_content::matching::KeyedNames::new(
                rows.iter()
                    .map(|row| (Box::from(row.path.as_str()), row.name.as_str())),
            ),
        }
    }

    /// The row of `file` is saved with `name`; `old` is its name before, if it was a row.
    fn saved(&mut self, file: &str, old: Option<&str>, name: &str) {
        if old.is_some_and(|old| old.to_lowercase() == name.to_lowercase()) {
            return;
        }
        indexed(1);
        self.names.put(file.into(), name);
    }

    /// The files whose names hold `words` (lower case, not empty).
    fn files_holding<'a>(&'a self, words: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.names.holding(words).map(|file| &**file)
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
        NAMES_INDEXED.get()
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
