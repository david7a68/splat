//! The plan of a session: its rows, read once for each change of the note, and the DM's acts on
//! them. Each act edits the note's words as typing does and leaves one Undo.
use super::{Plan, Sessions, plan_order::RowId};
use crate::{
    design::memo::Revision,
    encounter_run::{DeletedRun, FightSummary, RunTarget},
    encounters::PlanFight,
    lookup::{ContentIndex, NoteFile},
    resolved::Resolved,
    saved_runs::SavedRuns,
    sessions::{
        ActFault, Apply, Draft, Headings, NoteUndo, PlanLine, PlanLink, TaskLine, add_scene,
        change_line, each_linked_name, item_end, linked_names_in, plain_links, plan_entries_in,
        plan_links_in, ticked,
    },
    timeline::{self, Book, Kind, checks},
    world::StartFight,
};
use splat::content::links::same_name;
use splat_content::matching::choices::ChoiceList;
use splat_content_ui::note_editor::history::Snapshot;
use splat_content_ui::requests::{Ask, SceneLog};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use uuid::Uuid;

pub(super) use splat_session_records::encounters::{PlanNames as Targets, PlanTarget as Target};

/// A list longer than this gets a search.
pub const FIGHT_SEARCH_FROM: usize = 8;

/// A press in the plan that another page answers.
#[derive(Clone, Debug)]
pub enum PlanAct {
    StartFight(String),
    Resume(RunTarget),
    ContinueFight(RunTarget),
    WholeRun(PathBuf),
    NewFight,
    NewGroup,
    EditGroup(String),
    EditEncounter(Uuid),
    AddToFight(Uuid),
    BackToRun,
    ReadEntry(Uuid),
    OpenEventOnTimeline(String),
}

/// The file of a fight or a group: a pick names the file the DM saw, not its id or its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AddFile {
    pub id: Uuid,
    pub path: Arc<str>,
}

/// The fights and the groups that the Add menus list.
pub struct AddNames {
    pub revision: Revision,
    pub lists: [ChoiceList<AddFile>; 2],
}

impl AddNames {
    pub fn new(plan: &Plan<'_>) -> Self {
        let item = |id: Uuid, name: &str, path: &str| {
            let file = AddFile {
                id,
                path: path.into(),
            };
            (file, name.to_owned(), Some(path.to_owned()))
        };
        let fights = plan.fights.iter().map(|f| item(f.id, &f.name, &f.path));
        let groups = plan.groups.iter().map(|g| item(g.id, &g.name, &g.path));
        Self {
            revision: plan.fights_revision,
            lists: [ChoiceList::new(fights), ChoiceList::new(groups)],
        }
    }
}

/// The link to the picked file, if a reader of the plan would find that file by it.
pub(super) fn plan_link_to(
    targets: &Targets,
    group: bool,
    file: &AddFile,
) -> Result<String, String> {
    let path = &file.path;
    let picked = targets.picked(group, file.id, path).ok_or_else(|| {
        format!("{path} is no longer in the campaign, or it changed. Look at the list again.")
    })?;
    let name = targets.file(picked).0;
    let link = splat_session_records::encounters::file_link(path, name)?;
    let read = crate::sessions::each_link(&format!("- {link}"));
    let found = read.first().map(|(linked, _)| targets.resolve(linked));
    match found {
        Some(Resolved::One(target)) if target == picked => Ok(link),
        Some(Resolved::Many(all))
            if all
                .iter()
                .any(|&other| other != picked && same_name(targets.file(other).0, name)) =>
        {
            Err(format!(
                "More than one fight or group is named {name}, so the plan cannot link this one. Rename one of them, then add it."
            ))
        }
        Some(Resolved::Many(_)) => Err(format!(
            "Another file has the id of {path}, so the plan cannot link it. Remove the copy, then add it."
        )),
        _ => Err(format!(
            "A link to {name} would not lead to {path}, so the plan cannot link it. Rename it without # | [ ] ^, then add it."
        )),
    }
}

/// The note without `link`: a plan line with nothing else goes whole, and a link in a sentence
/// leaves its words.
fn unlink(body: &str, link: &PlanLink) -> String {
    let line = &body[link.line.clone()];
    let at = link.link.start - link.line.start;
    let end = link.link.end - link.line.start;
    let mark = line[..at].trim();
    let mark = mark.strip_prefix(['-', '*']).unwrap_or(mark).trim();
    let alone = ["", "[ ]", "[x]", "[X]"].contains(&mark)
        && checks::marked(&line[end..]).0.trim().is_empty();
    let mut out = body.to_owned();
    if alone {
        out.replace_range(link.line.clone(), "");
    } else {
        let target = &line[at + 2..end - 2];
        let label = target.rsplit('|').next().unwrap_or(target);
        out.replace_range(link.link.clone(), label);
    }
    out
}

/// One row of the plan, in the order of the note.
pub struct Row {
    pub name: String,
    pub what: What,
    /// What two rows never share: the kind, the file and how many rows of the kind come before.
    pub key: String,
    pub at: Option<usize>,
    /// `None` for a row that cannot move.
    pub id: Option<RowId>,
    pub(super) link: Option<PlanLink>,
}

pub enum What {
    Scene(Scene),
    /// The place in `Plan::fights`, and the day on a journey that the line was planned for.
    Fight(usize, Option<String>),
    /// The place in `Plan::groups`.
    Group(usize),
    /// The files that the name can be, and whether they are groups.
    Many(Vec<String>, bool),
}

/// A task line of the plan that names no fight and no group first.
pub struct Scene {
    pub task: TaskLine,
    pub nested: usize,
    pub detail: Option<String>,
    pub not_found: bool,
    pub fights: Vec<(StartFight, String)>,
    pub logs: Vec<(Uuid, String)>,
}

/// A line that this session wrote in the Log of a World entry.
pub struct LogLine {
    pub id: Uuid,
    pub name: String,
    pub words: String,
}

/// The plan as rows. Both the open note and the note in play are read into it.
#[derive(Default)]
pub struct Rows {
    pub list: Vec<Row>,
    pub changes: Vec<LogLine>,
    /// The Timeline events that the note links.
    pub linked: HashSet<String>,
    /// The place of the fight that Continue fight goes on with, if it is of this session.
    pub continues: Option<usize>,
    pub(super) targets: Arc<Targets>,
}

/// The words of a note, for `Rows::read`.
pub(super) struct Words<'a, 'b> {
    pub session: Option<Uuid>,
    pub path: Option<&'a Path>,
    pub headings: &'a Headings<'b>,
    pub linked: &'a [String],
}

/// The names of the campaign's fights and groups, and its saved runs.
#[derive(Clone, Copy)]
pub struct Files<'a> {
    targets: &'a Arc<Targets>,
    runs: &'a SavedRuns,
    read: [Option<Revision>; 2],
}

impl<'a> Files<'a> {
    pub(super) fn new(targets: &'a Arc<Targets>, runs: &'a SavedRuns) -> Self {
        let read = [None; 2];
        Self {
            targets,
            runs,
            read,
        }
    }
}

impl Plan<'_> {
    pub fn files(&self) -> Files<'_> {
        Files {
            targets: &self.targets,
            runs: self.saved_runs,
            read: [Some(self.fights_revision), Some(self.saved_runs_revision)],
        }
    }
}

impl timeline::page::PlanNames {
    pub fn files(&self) -> Files<'_> {
        Files {
            targets: &self.targets,
            runs: &self.saved_runs,
            read: [self.revision, self.saved_runs_revision],
        }
    }
}

fn world_detail(index: &ContentIndex, at: usize) -> String {
    let item = &index.items[at];
    let npc = crate::world::world_type(&item.entry) == crate::world::WorldType::NPC;
    let kind = if npc { "NPC" } else { &item.subtitle };
    let place = index.place_of(item.entry.id);
    let place = place.map_or("", |place| &index.items[place].entry.name);
    let facts = [kind, crate::world::status(&item.entry), place];
    let facts = facts.into_iter().filter(|part| !part.trim().is_empty());
    facts.collect::<Vec<_>>().join(" · ")
}

impl Scene {
    fn read(
        task: TaskLine,
        nested: usize,
        source: Option<&NoteFile>,
        index: Option<&ContentIndex>,
        logged: &HashSet<Uuid>,
    ) -> Self {
        let names = each_linked_name(&task.words);
        let mut scene = Self {
            task,
            nested,
            detail: None,
            not_found: false,
            fights: Vec::new(),
            logs: Vec::new(),
        };
        let Some(index) = index else { return scene };
        let mut found = Vec::new();
        let mut missing = 0;
        for name in &names {
            match index.resolve_link(name, source) {
                crate::world::Go::Item(at, _) if !found.contains(&at) => found.push(at),
                crate::world::Go::Missing(_) => missing += 1,
                _ => {}
            }
        }
        scene.not_found = !names.is_empty() && missing == names.len();
        let mut facts = Vec::new();
        for &at in &found {
            let (item, entry) = (&index.items[at], &index.items[at].entry);
            let same = |other: &&usize| index.items[**other].entry.name == entry.name;
            let label = match found.iter().filter(same).count() {
                1 => entry.name.clone(),
                _ => format!("{} · {}", entry.name, entry.path),
            };
            if crate::world::is_world(item) {
                let detail = world_detail(index, at);
                facts.push(match (logged.contains(&entry.id), names.len()) {
                    (true, _) => format!("{label} · {detail} · Logged this session"),
                    (false, 1) => detail,
                    _ => format!("{label} · {detail}"),
                });
            }
            if let Some(fight) = crate::world::start_fight(item, index) {
                scene.fights.push((fight, label.clone()));
            }
            if crate::world::edit::editable(item, index) {
                scene.logs.push((entry.id, label));
            }
        }
        scene.detail = (!facts.is_empty()).then(|| facts.join("  /  "));
        scene
    }

    /// The words outside the links, which start the field of `Add to Log`.
    fn log_words(&self) -> String {
        let words = splat_content::content::uses::map_link_words(&self.task.words, |_| "");
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let ends = |c: char| c.is_whitespace() || ":;,-–—".contains(c);
        words.trim_matches(ends).to_owned()
    }
}

impl crate::sessions::PlanEntry {
    pub(super) fn is_fight_line(&self, targets: &Targets) -> bool {
        self.form().is_fight_line(|word| targets.knows(word))
    }
}

/// How often each encounter was played in the session, by its id.
pub(super) fn played_in(
    events: &[timeline::Event],
    session: Option<Uuid>,
    runs: &SavedRuns,
    carry: bool,
) -> BTreeMap<Uuid, usize> {
    let mut played = BTreeMap::new();
    for event in events.iter().filter(|event| event.is_in(session)) {
        let Some(run) = event.run else { continue };
        if carry && runs.unfinished_with_id(run).is_some() {
            continue;
        }
        let mut files = runs.with_id(run);
        if let Some(file) = files.next()
            && files.all(|other| other.source == file.source)
        {
            *played.entry(file.source).or_default() += 1;
        }
    }
    played
}

/// Whether this plan line is still to come. Each play takes the first line of its encounter.
pub(super) fn take_played(
    played: &mut BTreeMap<Uuid, usize>,
    targets: &Targets,
    found: &Resolved<Target>,
) -> bool {
    let id = targets.occurrence_id(found);
    match id.and_then(|id| played.get_mut(&id)) {
        Some(done @ 1..) => {
            *done -= 1;
            false
        }
        _ => true,
    }
}

/// The scenes' whole lines, as the note holds them.
pub(super) fn scene_lines(found: &Headings<'_>, targets: &Targets) -> Vec<String> {
    let entries = plan_entries_in(found).into_iter();
    let scenes = entries.filter(|entry| !entry.is_fight_line(targets));
    scenes
        .filter_map(|entry| match entry.line {
            PlanLine::Task(task) => Some(task.line),
            PlanLine::Links(_) => None,
        })
        .collect()
}

impl Rows {
    pub(super) fn read(
        note: &Words<'_, '_>,
        events: &[timeline::Event],
        starts: &[Option<u64>],
        files: Files<'_>,
        index: Option<&ContentIndex>,
    ) -> Self {
        let Files { targets, runs, .. } = files;
        let body = note.headings.body();
        let lines: Vec<&str> = body.split('\n').collect();
        let line_starts: Vec<_> = lines
            .iter()
            .scan(0, |start, line| {
                let at = *start;
                *start += line.len() + 1;
                Some(at)
            })
            .collect();
        let line_of = |link: &PlanLink| line_starts.binary_search(&link.line.start).ok();

        let mut logged = HashSet::new();
        let mut changes = Vec::new();
        for (source, line) in index.zip(note.path).into_iter().flat_map(|(i, p)| {
            let lines = i.world_changes(p).into_iter();
            lines.map(move |(source, line)| (&i.items[source].entry, line))
        }) {
            logged.insert(source.id);
            changes.push(LogLine {
                id: source.id,
                name: source.name.clone(),
                words: line.words(),
            });
        }
        let source =
            index.and_then(|i| Some(NoteFile::session(&i.campaign.as_ref()?.path, note.path?)));

        let mut list = Vec::new();
        let mut add = |name: String, what: What, at: Option<usize>, link: Option<PlanLink>| {
            list.push(Row {
                name,
                what,
                key: String::new(),
                at,
                id: None,
                link,
            });
        };
        let many = |found: &[Target], group| {
            let path = |target: &Target| targets.file(*target).1.to_owned();
            What::Many(found.iter().map(path).collect(), group)
        };
        let mut played = played_in(events, note.session, runs, false);
        for entry in plan_entries_in(note.headings) {
            if !entry.is_fight_line(targets)
                && let PlanLine::Task(task) = entry.line
            {
                let (name, at) = (plain_links(&task.words), task.at);
                let nested = item_end(&lines, at) - at - 1;
                let scene = Scene::read(task, nested, source.as_ref(), index, &logged);
                add(name, What::Scene(scene), Some(at), None);
                continue;
            }
            for link in entry.links {
                let found = targets.resolve(&link.name);
                let fight = targets.has_fight(&link.name);
                if !fight || !take_played(&mut played, targets, &found) {
                    continue;
                }
                let (name, what) = match &found {
                    Resolved::One(Target::Fight(at)) => {
                        let day = checks::marked(&link.words).1;
                        let day = day.and_then(|mark| mark.day_words(events, starts, note.session));
                        let name = targets.file(Target::Fight(*at)).0;
                        (name.to_owned(), What::Fight(*at, day))
                    }
                    Resolved::Many(found) => (link.name.clone(), many(found, false)),
                    _ => continue,
                };
                add(name, what, line_of(&link), Some(link));
            }
        }
        // A group shows wherever the note links it; its first plan link gives its place.
        let mut plan_links = HashMap::new();
        for link in plan_links_in(note.headings) {
            if let Resolved::One(group @ Target::Group(_)) = targets.resolve(&link.name) {
                plan_links.entry(group).or_insert(link);
            }
        }
        let mut seen = HashSet::new();
        for name in linked_names_in(note.headings) {
            if targets.has_fight(&name) {
                continue;
            }
            match targets.resolve(&name) {
                Resolved::One(group @ Target::Group(at)) if seen.insert(group) => {
                    let link = plan_links.remove(&group);
                    let name = targets.file(group).0.to_owned();
                    let at_line = link.as_ref().and_then(line_of);
                    add(name, What::Group(at), at_line, link);
                }
                Resolved::Many(found) => add(name, many(&found, true), None, None),
                _ => {}
            }
        }
        list.sort_by_key(|row| row.at.unwrap_or(usize::MAX));
        tell_apart(&mut list, &lines);
        super::plan_order::identify(&mut list, &lines);

        let last = timeline::last_play(events);
        let of_last = |event: &timeline::Event| event.is_in(note.session) && event.run == last;
        Self {
            list,
            changes,
            linked: note.linked.iter().cloned().collect(),
            continues: last.and_then(|_| events.iter().position(of_last)),
            targets: targets.clone(),
        }
    }

    /// A plan with no rows.
    pub(super) fn none(files: Files<'_>) -> Self {
        Self {
            targets: files.targets.clone(),
            ..Self::default()
        }
    }

    pub fn scenes(&self) -> usize {
        self.list.iter().filter(|row| row.is_scene()).count()
    }

    fn target(row: &Row) -> Option<Target> {
        match row.what {
            What::Fight(at, _) => Some(Target::Fight(at)),
            What::Group(at) => Some(Target::Group(at)),
            _ => None,
        }
    }

    /// Whether the fight or group that `name` links is still to come. `None` when `name` is not
    /// one file.
    pub fn plans(&self, name: &str) -> Option<bool> {
        let found = self.targets.resolve(name);
        let found = Some(*found.one()?);
        Some(self.list.iter().any(|row| Self::target(row) == found))
    }

    /// The first fight still to come, and the first line of encounter `fight`.
    pub(super) fn fight_line(&self, fight: Option<usize>) -> Option<&PlanLink> {
        let planned = |row: &&Row| match row.what {
            What::Fight(at, _) => fight.is_none_or(|fight| fight == at),
            _ => false,
        };
        self.list.iter().find(planned)?.link.as_ref()
    }
}

impl Row {
    pub fn is_scene(&self) -> bool {
        matches!(self.what, What::Scene(_))
    }
}

/// Each row's own key. Scenes of the same words take their first nested line, or a number.
fn tell_apart(list: &mut [Row], lines: &[&str]) {
    let mut names = HashMap::<String, usize>::new();
    for row in list.iter().filter(|row| row.is_scene()) {
        *names.entry(row.name.clone()).or_default() += 1;
    }
    let mut seen = HashMap::<String, usize>::new();
    let mut kinds = [0; 4];
    for row in list {
        let kind = match &mut row.what {
            What::Scene(scene) => {
                let (total, nth) = (names[&row.name], seen.entry(row.name.clone()).or_default());
                *nth += 1;
                if total > 1 {
                    let under = lines[scene.task.at + 1..][..scene.nested].first();
                    let under = under.map(|line| line.trim().trim_start_matches(['-', '*', ' ']));
                    let place = match under.filter(|under| !under.is_empty()) {
                        Some(under) => plain_links(under),
                        None => format!("{nth} of {total}"),
                    };
                    row.name = format!("{} · {place}", row.name);
                    let not_found = scene.not_found.then(|| "Not found".to_owned());
                    let detail = scene.detail.take().or(not_found);
                    let detail = detail.map(|detail| format!("{place} · {detail}"));
                    scene.detail = Some(detail.unwrap_or(place));
                }
                0
            }
            What::Fight(..) => 1,
            What::Group(_) => 2,
            What::Many(..) => 3,
        };
        let word = ["scene", "fight", "group", "many"][kind];
        row.key = format!("{word}-{}", kinds[kind]);
        kinds[kind] += 1;
    }
}

/// The second line of a planned fight, with the ranges of its strong words: a paused run's
/// state, or its day, its creatures and its difficulty.
pub fn fight_words(
    fight: &PlanFight,
    day: Option<&str>,
    running: bool,
) -> (String, Vec<Range<usize>>) {
    if let Some(saved) = fight.saved.as_ref().filter(|_| !running) {
        return (saved.state_words(true), Vec::new());
    }
    let roster = crate::difficulty::Summary {
        party: 0,
        members: fight.summary.members.clone(),
        facts: fight.summary.facts.clone(),
    };
    let facts = [day.unwrap_or_default().to_owned(), roster.text()];
    let facts: Vec<_> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
    let mut words = facts.join(" · ");
    let mut strong = Vec::new();
    for (at, (part, is_word)) in fight.difficulty.parts().iter().flatten().enumerate() {
        let part = part.strip_prefix(" · ").filter(|_| at == 0).unwrap_or(part);
        if at == 0 && !words.is_empty() {
            words.push_str(" · ");
        }
        if *is_word {
            strong.push(words.len()..words.len() + part.len());
        }
        words.push_str(part);
    }
    (words, strong)
}

/// Where a note's words come from: the open draft at its revision, or the file as the last disk
/// check read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteSource {
    Draft(u64),
    Disk(u64),
}

/// Why the plan of the session in play cannot be read, and the DM's next step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayedFault {
    pub words: String,
    pub next: &'static str,
}

/// A session note that is not open, as the last disk check read it.
struct Watched {
    path: PathBuf,
    also: Vec<PathBuf>,
    check: u64,
    read: u64,
    body: Result<String, PlayedFault>,
    snapshot: Option<Snapshot>,
}

impl Watched {
    fn look(
        id: Uuid,
        path: &Path,
        also: &[PathBuf],
        root: Option<&Path>,
    ) -> Result<String, PlayedFault> {
        let name = |path: &Path| {
            let short = root.and_then(|root| path.strip_prefix(root).ok());
            short.unwrap_or(path).display().to_string()
        };
        let fault = |words, next| Err(PlayedFault { words, next });
        const CHECK: &str = "Check the file, then open it in Session.";
        if !also.is_empty() {
            let files = std::iter::once(path).chain(also.iter().map(PathBuf::as_path));
            let files = files.map(name).collect::<Vec<_>>().join(" and ");
            return fault(
                format!("Two files claim this session’s note: {files}."),
                "Merge the notes and keep one copy in the campaign.",
            );
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => splat_content_ui::note_editor::normalise_line_endings(&text).into_owned(),
            Err(error) => {
                let why = splat_content::file_fault::cause(&error);
                let words = format!(
                    "Splat cannot read this session’s note, {}: {why}",
                    name(path)
                );
                return fault(words, CHECK);
            }
        };
        let note = splat_content_ui::session_notes::parse_note(path, &text);
        if note.is_none_or(|note| note.id != id) {
            let words = format!(
                "Splat cannot read the properties of this session’s note, {}.",
                name(path)
            );
            return fault(words, CHECK);
        }
        Ok(crate::sessions::body_of(&text).to_owned())
    }
}

#[derive(PartialEq)]
struct RowsKey {
    source: NoteSource,
    book: Revision,
    files: [Option<Revision>; 2],
    index: Option<u64>,
}

/// How a played fight ended, or why its run cannot be read.
pub type FightEnd = Rc<Result<FightSummary, String>>;

/// The plan's reads: the notes that are not open, and the rows of each note.
#[derive(Default)]
pub(super) struct Reads {
    notes: HashMap<Uuid, Watched>,
    count: u64,
    rows: HashMap<Uuid, (RowsKey, Rc<Rows>)>,
    fight: Option<(Uuid, Revision, FightEnd)>,
}

impl Reads {
    /// A session was chosen or files were written: read each note that is not open again.
    pub(super) fn forget(&mut self) {
        self.notes.clear();
        self.rows.clear();
    }

    pub(super) fn forget_fight(&mut self) {
        self.fight = None;
    }
}

/// The words of the Scene field, by session. A field that closes parks its words.
#[derive(Default)]
pub(super) struct SceneDrafts {
    open: Option<(Uuid, String)>,
    parked: BTreeMap<Uuid, String>,
}

pub(super) type SceneBackup<'a> = (Option<(Uuid, &'a str)>, &'a BTreeMap<Uuid, String>);

impl SceneDrafts {
    pub(super) fn line(&self) -> Option<(Uuid, &str)> {
        let (id, words) = self.open.as_ref()?;
        (!words.is_empty()).then_some((*id, words))
    }

    pub(super) fn set_words(&mut self, words: String) {
        if let Some((_, open)) = &mut self.open {
            *open = words;
        }
    }

    pub(super) fn park(&mut self) {
        if let Some((id, words)) = self.open.take()
            && !words.is_empty()
        {
            self.parked.insert(id, words);
        }
    }

    pub(super) fn select(&mut self, session: Option<Uuid>) {
        self.park();
        self.open = session.and_then(|id| Some((id, self.parked.remove(&id)?)));
    }

    pub(super) fn open(&mut self, id: Uuid) {
        self.select(Some(id));
        self.open.get_or_insert_default().0 = id;
    }

    /// `id` is a new note. It takes the words of `missing`, the note it replaces.
    pub(super) fn recreated(&mut self, missing: Option<Uuid>, id: Uuid) {
        self.park();
        if let Some(words) = missing.and_then(|missing| self.parked.remove(&missing)) {
            self.open = Some((id, words));
        }
    }

    pub(super) fn has_parked(&self, id: Uuid) -> bool {
        self.parked.contains_key(&id)
    }

    pub(super) fn restore(&mut self, parked: BTreeMap<Uuid, String>, session: Option<Uuid>) {
        self.parked = parked;
        self.select(session);
    }

    pub(super) fn backup(&self) -> Option<SceneBackup<'_>> {
        let line = self.line();
        (line.is_some() || !self.parked.is_empty()).then_some((line, &self.parked))
    }

    pub(super) fn delete(&mut self, id: Uuid, all_removed: bool) -> Option<(Uuid, String)> {
        self.park();
        // A copy that stayed still owns the words.
        let words = all_removed.then(|| self.parked.remove(&id)).flatten()?;
        Some((id, words))
    }

    /// The words of a session that came back, unless it has newer ones.
    pub(super) fn undo(&mut self, (id, words): (Uuid, String)) {
        match &mut self.open {
            Some((owner, open)) if *owner == id => {
                if open.is_empty() {
                    *open = words;
                }
            }
            _ => {
                self.parked.entry(id).or_insert(words);
            }
        }
    }
}

/// The row that the next draw brings into view.
#[derive(Clone, Debug, PartialEq)]
pub enum Reveal {
    Event(String),
    Added,
}

/// The view of the open plan. A change of session starts a new one.
#[derive(Default)]
pub struct Scenes {
    pub show_changes: bool,
    pub show_log: bool,
    pub link_error: Option<String>,
    /// The DM's choice for the scenes; `None` folds them when the rows do not fit.
    pub folded: Option<bool>,
    /// The Scene field takes the keyboard on its next draw.
    pub focus_now: bool,
    /// The key of the open row: an event's id, or `Row::key` with its file.
    pub open: Option<String>,
    pub reveal: Option<Reveal>,
}

impl Sessions {
    /// Where the words of `note` come from now. A file is read once at each disk check.
    pub(super) fn note_source(&mut self, id: Uuid) -> NoteSource {
        if let Some(draft) = self.session_draft(id) {
            return NoteSource::Draft(draft.revision());
        }
        let (check, root) = (self.disk_checks, self.campaign_root());
        let Some(note) = self.gv_note_of(id) else {
            return NoteSource::Disk(0);
        };
        let (path, also) = (note.path.clone(), note.also.clone());
        let kept = self.reads.notes.get_mut(&id);
        let kept = kept.filter(|kept| kept.path == path && kept.also == also);
        if let Some(kept) = &kept
            && kept.check == check
        {
            return NoteSource::Disk(kept.read);
        }
        let body = Watched::look(id, &path, &also, root.as_deref());
        if let Some(kept) = kept.filter(|kept| kept.body == body) {
            kept.check = check;
            return NoteSource::Disk(kept.read);
        }
        self.reads.count += 1;
        let read = self.reads.count;
        self.reads.notes.insert(
            id,
            Watched {
                path,
                also,
                check,
                read,
                body,
                snapshot: None,
            },
        );
        NoteSource::Disk(read)
    }

    pub(super) fn source_words(
        &self,
        note: Uuid,
        source: NoteSource,
    ) -> Result<&str, Option<&PlayedFault>> {
        match source {
            NoteSource::Draft(_) => self.draft.as_ref().map(|draft| draft.body.as_str()),
            NoteSource::Disk(_) => match &self.reads.notes.get(&note).ok_or(None)?.body {
                Ok(body) => Some(body.as_str()),
                Err(fault) => return Err(Some(fault)),
            },
        }
        .ok_or(None)
    }

    /// The words of a note that is not open, for a reader that keeps its place.
    pub(super) fn read_snapshot(&mut self, note: Uuid) -> Option<Snapshot> {
        self.note_source(note);
        let kept = self.reads.notes.get_mut(&note)?;
        let body = kept.body.as_ref().ok()?;
        let read = || splat_content_ui::note_draft::NoteBody::new(body).snapshot();
        Some(kept.snapshot.get_or_insert_with(read).clone())
    }

    pub(super) fn session_draft(&mut self, note: Uuid) -> Option<&mut Draft> {
        self.draft.as_mut().filter(|_| self.selected == Some(note))
    }

    /// `note` was written while it was not open.
    pub(super) fn read_note_again(&mut self, note: Uuid, path: &Path) {
        if self.gv_note_of(note).is_some_and(|note| note.path == path) {
            self.read_file_again(path);
        } else {
            self.refresh();
        }
        self.last_time = None;
        self.reads.notes.remove(&note);
    }

    /// The plan of `note`, read again only when its words, the Timeline, the campaign's files or
    /// the index changed.
    pub fn plan_rows(
        &mut self,
        note: Uuid,
        book: &Book,
        files: Files<'_>,
        index: Option<&ContentIndex>,
    ) -> Result<Rc<Rows>, PlayedFault> {
        let source = self.note_source(note);
        let key = RowsKey {
            source,
            book: book.revision(),
            files: files.read,
            index: index.map(ContentIndex::generation),
        };
        if let Some((kept, rows)) = self.reads.rows.get(&note)
            && *kept == key
        {
            return Ok(rows.clone());
        }
        let body = match self.source_words(note, source) {
            Ok(body) => body,
            Err(Some(fault)) => return Err(fault.clone()),
            Err(None) => return Ok(Rc::default()),
        };
        let draft = self.draft.as_ref();
        let draft = draft.filter(|_| matches!(source, NoteSource::Draft(_)));
        let (headings, linked, path);
        match draft {
            Some(draft) => {
                headings = draft.body.headings();
                linked = draft.body.mentions().to_vec();
                path = Some(draft.path.as_path());
            }
            None => {
                headings = Arc::new(crate::sessions::headings(body));
                linked = timeline::referenced_ids(body);
                path = self.reads.notes.get(&note).map(|kept| kept.path.as_path());
            }
        }
        let words = Words {
            session: Some(note),
            path,
            headings: &headings,
            linked: &linked,
        };
        let mut rows = Rows::read(&words, book.events(), &book.shape().starts, files, index);
        if book.unreadable().is_some() {
            rows.continues = None;
        }
        let rows = Rc::new(rows);
        self.reads.rows.insert(note, (key, rows.clone()));
        Ok(rows)
    }

    /// The plan of the open note.
    pub fn open_plan(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&ContentIndex>,
    ) -> Rc<Rows> {
        let open = self.selected.filter(|_| self.draft.is_some());
        let rows = open.map(|note| self.plan_rows(note, book, plan.files(), index));
        rows.and_then(Result::ok).unwrap_or_default()
    }

    pub fn gv_plan_count(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&ContentIndex>,
    ) -> usize {
        let events = book.shape().of_session(self.selected).len();
        events + self.open_plan(book, plan, index).list.len()
    }

    pub fn gv_played(&mut self) -> Option<Uuid> {
        match self.played_session() {
            super::Played::Session(played) => Some(played),
            _ => None,
        }
    }

    pub fn plan_view(&mut self) -> &mut Scenes {
        &mut self.scenes
    }

    pub fn toggle_row(&mut self, key: String) {
        let open = (self.scenes.open.as_ref() != Some(&key)).then_some(key);
        self.scenes.show_log = false;
        self.scenes.reveal = open.clone().map(Reveal::Event);
        self.scenes.open = open;
    }

    /// The end of a played fight, read again when the list of saved runs changes.
    pub fn played_fight(&mut self, run: Uuid, plan: &Plan<'_>) -> FightEnd {
        let listing = plan.saved_runs_revision;
        if let Some((kept, seen, summary)) = &self.reads.fight
            && (*kept, *seen) == (run, listing)
        {
            return summary.clone();
        }
        let read = || {
            use splat_campaign::{encounter_run as runs, file_batch::Print};
            let missing = || "The run folder is not available.".to_owned();
            let directory = plan.run_directory.as_deref().ok_or_else(missing)?;
            let campaign = self.campaign_id().ok_or_else(missing)?;
            let path = plan.saved_runs.resolve(directory, run);
            let path = path.map_err(crate::encounter_run::FindRunFault::message)?;
            let bytes = runs::read_saved_bytes(&path)?;
            let seen = plan.saved_runs.at(&path).and_then(|row| row.seen);
            if seen.is_some_and(|seen| Print::of(&bytes) != seen) {
                let path = path.display();
                return Err(format!("{path} changed. Reload the saved runs."));
            }
            let saved = runs::reopen_file(&path, &bytes, campaign)?;
            Ok(runs::saved_summary(&saved))
        };
        let summary =
            Rc::new(read().map_err(|why| format!("This fight’s run cannot be read. {why}")));
        self.reads.fight = Some((run, listing, summary.clone()));
        summary
    }

    /// One change of the words of `note`, through its open draft or a draft of its own, which
    /// must save.
    pub(super) fn write_note(
        &mut self,
        note: Uuid,
        change: impl FnOnce(&str) -> Option<String>,
    ) -> Result<NoteUndo, ActFault> {
        let open = self.session_draft(note).is_some();
        match self.with_note(note, |draft| draft.apply(note, Apply::Now, change)) {
            Err(ActFault::NotSaved(_, undo)) if open => Ok(undo),
            done => done,
        }
    }

    pub(super) fn undo_write(&mut self, note: Uuid, undo: &NoteUndo) -> Result<(), String> {
        let open = self.session_draft(note).is_some();
        match self.with_note(note, |draft| undo.undo(draft)) {
            Err(ActFault::NotSaved(..)) if open => Ok(()),
            done => done.map_err(|fault| fault.words().to_owned()),
        }
    }

    /// A change of the open plan with its result and Undo, or why nothing changed.
    fn change_plan(
        &mut self,
        [said, undo, not_done]: [String; 3],
        change: impl FnOnce(&str) -> Option<String>,
    ) {
        let Some(note) = self.selected else { return };
        match self.write_note(note, change) {
            Ok(act) => self.note_done(said, undo, act),
            Err(ActFault::LineChanged) => self
                .acts
                .refuse(format!("{not_done} Its plan line changed. Try again.")),
            Err(fault) => self.acts.refuse(format!("{not_done} {}", fault.words())),
        }
    }

    pub fn add_event(&mut self, kind: Kind, book: &mut Book, runs: &SavedRuns) {
        if book.unreadable().is_some() {
            return;
        }
        let id = book.add(kind, self.selected);
        let to = self.added_to_name(self.selected);
        book.record_added(&id, to.as_deref(), runs);
        self.scenes.open = None;
        self.scenes.reveal = Some(Reveal::Event(id));
    }

    pub fn remove_event(&mut self, id: &str, book: &mut Book) {
        book.remove(id, self.mentioning(id));
        self.scenes.open = None;
    }

    /// The Scene field of `session`, and its words.
    pub fn scene_field(&self) -> Option<(Uuid, &str)> {
        let (owner, words) = self.scene_drafts.open.as_ref()?;
        (Some(*owner) == self.selected).then_some((*owner, words))
    }

    pub fn open_scene_field(&mut self) {
        if let Some(id) = self.selected {
            self.scene_drafts.open(id);
            self.scenes.link_error = None;
            self.scenes.focus_now = true;
        }
    }

    pub fn type_scene(&mut self, session: Uuid, words: String) {
        if self
            .scene_field()
            .is_some_and(|(owner, _)| owner == session)
        {
            self.scene_drafts.set_words(words);
            self.scenes.link_error = None;
        }
    }

    pub fn close_scene_field(&mut self) {
        self.scene_drafts.park();
        self.scenes.link_error = None;
    }

    /// The words of the Scene field become a scene, and the field is ready for the next.
    pub fn add_typed_scene(&mut self) {
        let words = self.scene_field().map(|(_, words)| words.trim().to_owned());
        let Some(words) = words.filter(|words| !words.is_empty()) else {
            return;
        };
        if self.add_scene(&words, "scene") {
            self.scene_drafts.set_words(String::new());
            self.scenes.focus_now = true;
        }
    }

    /// A task line in the plan: a `scene`, or a `reminder` of a rest.
    pub fn add_scene(&mut self, words: &str, kind: &str) -> bool {
        let name = plain_links(words);
        let said = match kind {
            "scene" => "Scene added.",
            _ => "Reminder added.",
        };
        let undo = format!("Undo add {kind} “{name}”");
        let added = self.insert_line(said.to_owned(), undo, |body| {
            *body = add_scene(body, words)?;
            Ok(())
        });
        if let Err(why) = &added {
            self.acts.refuse(format!("“{name}” was not added. {why}"));
            return false;
        }
        self.reveal_added();
        true
    }

    pub(super) fn reveal_added(&mut self) {
        self.scenes.reveal = Some(Reveal::Added);
        self.scenes.folded = Some(false);
    }

    pub fn tick(&mut self, task: &TaskLine) {
        let Some(note) = self.selected else { return };
        let line = ticked(&task.line, !task.done);
        let done = self.with_note(note, |draft| {
            draft.apply_own(note, Apply::Now, |text| {
                change_line(text, task.at, &task.line, Some(&line))
            })
        });
        match done {
            Ok(()) | Err(ActFault::NotSaved(..) | ActFault::KeptInDraft(_)) => {}
            Err(fault) => {
                let name = plain_links(&task.words);
                let why = fault.words();
                self.acts.refuse(format!("“{name}” was not changed. {why}"));
            }
        }
    }

    /// A rest of the party ticks its reminder in the open plan.
    pub fn complete_rest(&mut self, session: Uuid, rest: &str) {
        let Some(draft) = self.session_draft(session) else {
            return;
        };
        let mut lines = crate::sessions::plan_lines(&draft.body).into_iter();
        let task = lines.find_map(|line| match line {
            PlanLine::Task(task) if !task.done && task.words == rest => Some(task),
            _ => None,
        });
        if let Some(task) = task {
            self.tick(&task);
        }
    }

    pub fn remove_row(&mut self, row: &Row) {
        let name = &row.name;
        let words = [
            format!("Removed “{name}” from the plan."),
            format!("Undo remove {name}"),
            format!("“{name}” was not removed."),
        ];
        if let What::Scene(Scene { task, .. }) = &row.what {
            return self.change_plan(words, |text| {
                let mut lines: Vec<_> = text.split_inclusive('\n').collect();
                if lines.get(task.at)?.trim_end_matches('\n') != task.line {
                    return None;
                }
                let end = item_end(&lines, task.at);
                lines.drain(task.at..end);
                Some(lines.concat())
            });
        }
        let Some(link) = &row.link else {
            let why = "has no link in the plan. Check the rest of the note.";
            return self.acts.refuse(format!("{name} {why}"));
        };
        self.change_plan(words, |body| {
            link.stands_in(body).then(|| unlink(body, link))
        });
    }

    pub fn log_scene(&mut self, scene: &Scene, at: usize) {
        let Some((entry, name)) = scene.logs.get(at).cloned() else {
            return;
        };
        let session = self.selected.and_then(|id| {
            let link = self.link_to(id)?;
            Some(crate::world::SceneSession { id, link })
        });
        self.asks.push(Ask::SceneLog(SceneLog {
            entry,
            name,
            words: scene.log_words(),
            session,
        }));
    }

    pub fn delete_run(&mut self, target: &RunTarget, book: &Book, plan: &Plan<'_>) {
        if target.id.is_some() && target.id == book.open_id() {
            return self.acts.refuse("Close this fight first.");
        }
        let Some(campaign) = self.campaign_id() else {
            return;
        };
        let directory = plan.run_directory.as_deref();
        let run = target.verify(plan.saved_runs, directory, campaign);
        let deleted = match run.and_then(DeletedRun::delete) {
            Ok(deleted) => deleted,
            Err(why) => return self.acts.refuse(why),
        };
        self.asks.push(Ask::ReadRuns);
        self.acts.done(
            target.path.display(),
            deleted.message(),
            format!("Undo delete run “{}”", deleted.encounter),
            move |sessions| {
                deleted.restore()?;
                sessions.asks.push(Ask::ReadRuns);
                Ok(())
            },
        );
        if let Some(session) = self.selected {
            self.acts.owned_by(session);
        }
    }

    /// Why a run that the plan asked for did not open.
    pub fn plan_fight_answer(&mut self, why: Option<String>) {
        if let Some(why) = why {
            self.acts.refuse(why);
            self.acts.offer("Open Encounters", |sessions| {
                sessions.asks.push(Ask::Encounters);
            });
        }
    }

    pub fn encounter_not_opened(&mut self, why: String) {
        self.acts.refuse(why);
    }

    pub fn selected_id(&self) -> Option<Uuid> {
        self.selected
    }

    pub fn add_names(&mut self, plan: &Plan<'_>) -> Arc<AddNames> {
        let made = || Arc::new(AddNames::new(plan));
        self.add_names.get_or(plan.fights_revision, made).clone()
    }
}

/// A played fight's players, in the order of the party bar, then the ones who left it.
pub fn in_party_order<'a>(
    rows: &'a [crate::encounter_run::FightRow],
    party: &[Uuid],
) -> Vec<&'a crate::encounter_run::FightRow> {
    let mut players: Vec<_> = rows.iter().filter(|row| row.player).collect();
    let place = |id| party.iter().position(|other| *other == id);
    players.sort_by_key(|row| place(row.id).unwrap_or(usize::MAX));
    players
}

#[cfg(test)]
pub(super) fn targets(
    fights: &[PlanFight],
    groups: &[Arc<crate::encounter_run::RunGroup>],
) -> Arc<Targets> {
    let fights = fights
        .iter()
        .map(|f| (f.name.as_str(), f.path.as_str(), f.id));
    let groups = groups
        .iter()
        .map(|g| (g.name.as_str(), g.path.as_str(), g.id));
    Arc::new(Targets::new(fights, groups))
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
