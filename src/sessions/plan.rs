//! The plan of a session: its rows, read once for each change of the note, and the DM's acts on
//! them. Each act edits the note's words as typing does and leaves one Undo.
use super::{
    Campaign, Note, OpenFight, Plan, Sessions,
    plan_order::{Item, RowId, item_span},
};
use crate::sessions::folder_read::relative_to;
use crate::{
    design::{ResultOrder, Tone, acts::Redo, memo::Revision, resolved::Resolved},
    encounter_run::{DeletedRun, FightSummary, FindRunFault, PlanPlace, RunTarget, SavedRunInfo},
    encounters::{DraftFight, PlanFight},
    lookup::{ContentIndex, card::Destination},
    saved_runs::SavedRuns,
    sessions::{
        ActFault, Draft, Headings, NoteUndo, PlanLink, TaskLine, add_scene, bare, change_line,
        plain_links, plan_entries_in, ticked, xp_in_note,
    },
    timeline::{self, Book, checks},
    world::SceneSession,
};
use splat::content::links::{Inside, same_name};
use splat_campaign::file_batch::NoteDeletion;
use splat_content::matching::choices::{ChoiceList, ChoiceRow};
use splat_content_ui::note_editor::history::Snapshot;
use splat_content_ui::requests::{Ask, PlanRetry, SceneLog};
use splat_session_records::difficulty::{Difficulty, Summary};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use uuid::Uuid;

pub(super) use splat_session_records::encounters::{PlanNames as Targets, PlanTarget as Target};

/// One pending request. The step keeps its file until the ledger confirms success.
pub(super) struct RunUndo {
    order: crate::design::ResultOrder,
    target: RunTarget,
    held: Rc<std::cell::RefCell<Option<DeletedRun>>>,
}

/// A press in the plan that another page answers.
#[derive(Clone, Debug)]
pub enum PlanAct {
    StartFight(String),
    StartPlanned(String, PlanPlace),
    /// Only a planned row needs the note that gave it its choice.
    Resume(RunTarget, Option<Uuid>),
    ContinueFight(RunTarget),
    WholeRun(PathBuf),
    NewFight,
    /// With its name, or none yet.
    NewGroup(String),
    EditGroup(Uuid),
    EditEncounter(Uuid),
    AddToFight(Uuid),
    BackToRun,
    ReadEntry(Uuid),
    OpenEventOnTimeline(String),
}

pub use splat_session_records::encounters::AddFile;

/// The fights and the groups that the Add menus list, and what the DM chooses each by.
pub struct AddNames {
    pub revision: Revision,
    pub lists: [ChoiceList<AddFile>; 2],
    about: [Vec<String>; 2],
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
        let fight = |fight: &PlanFight| about_fight("", &fight.difficulty, &fight.summary);
        let about = [
            plan.fights.iter().map(fight).collect(),
            plan.groups.iter().map(|group| group.summary()).collect(),
        ];
        Self {
            revision: plan.fights_revision,
            lists: [ChoiceList::new(fights), ChoiceList::new(groups)],
            about,
        }
    }
}

/// What the DM chooses a fight by.
fn about_fight(state: &str, difficulty: &Difficulty, summary: &Summary) -> String {
    let rating = difficulty.rating.as_ref();
    let rating = rating.map(|rating| rating.form());
    crate::design::joined([state.to_owned(), rating.unwrap_or_default(), summary.text()])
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
    let others = targets
        .copies(group, file.id)
        .filter(|&other| other != picked);
    let copies = others
        .map(|other| targets.file(other).1)
        .collect::<Vec<_>>();
    if !copies.is_empty() {
        return Err(format!(
            "Another file has the id of {path}, so the plan cannot link this one. Compare it with {}. Move the extra copy outside the campaign, then add it.",
            copies.join(", ")
        ));
    }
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
        _ => Err(format!(
            "A link to {name} would not lead to {path}, so the plan cannot link it. Rename it without # | [ ] ^, then add it."
        )),
    }
}

/// The note without `link`: a plan line with nothing else goes whole, and a link in a sentence
/// leaves its words.
fn unlink(body: &str, link: &PlanLink) -> String {
    let words = &body[link.link.clone()];
    let alone = checks::marked(bare(&link.words)).0.trim() == words;
    let (at, left) = match alone {
        true => (&link.line, ""),
        false => (
            &link.link,
            Inside::whole(words).map_or(words, |link| link.shown()),
        ),
    };
    let mut out = body.to_owned();
    out.replace_range(at.clone(), left);
    out
}

/// One row of the plan, in the order of the note.
pub struct Row {
    pub name: String,
    pub what: What,
    /// What the row says and its number among equal rows, never its place: a menu or details that
    /// are open for this row close when it goes away.
    pub id: RowId,
    pub number: usize,
    pub moves: bool,
    pub item: Item,
    /// `None` for a rest: its line has no link.
    link: Option<PlanLink>,
    /// Its number among the pending lines of this encounter. Zero for a single line.
    ordinal: usize,
    pub place: Option<PlanPlace>,
    setup: Setup,
}

/// A run started outside the plan uses the first line with no setup of its own.
enum Setup {
    Waiting(Uuid),
    FirstFree,
    Other,
}

impl Row {
    fn paused(&self) -> Option<Uuid> {
        match self.setup {
            Setup::Waiting(id) => Some(id),
            _ => None,
        }
    }

    fn holds(&self, place: Option<&PlanPlace>) -> bool {
        let Some(place) = place else {
            return matches!(self.setup, Setup::FirstFree);
        };
        self.place
            .as_ref()
            .is_some_and(|here| here.session == place.session)
            && self.link.as_ref().is_some_and(|link| link.matches(place))
    }
}

pub enum What {
    /// The place in `Plan::fights`, and the day on a journey that the line was planned for.
    Fight(usize, Option<String>),
    /// The place in `Plan::groups`.
    Group(usize),
    /// The files that the name can be, and whether they are groups.
    Many(Vec<String>, bool),
    /// A rest that the DM planned and did not tick.
    Rest(timeline::Kind),
}

/// The rest that a task to do in the plan stands for.
fn planned_rest(line: Option<&TaskLine>) -> Option<timeline::Kind> {
    let task = line?;
    let rests = [timeline::Kind::ShortRest, timeline::Kind::LongRest];
    let mut rests = rests.into_iter().filter(|_| !task.done);
    rests.find(|rest| rest.word() == task.words)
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
    /// None for a view with no session note. An unreadable map cannot act as an empty one.
    pub(super) carried: Option<FightLinks>,
    /// A played fight no longer has a matching line. Its other lines stay playable.
    pub(super) unmatched: Option<String>,
    /// Encounters whose travel marks a damaged carry map hid.
    pub(super) hidden_days: HashSet<usize>,
    pub(super) started: HashSet<Uuid>,
    /// The first pending row for a file, and the row for each travel check.
    pub(super) planned: HashMap<(Target, Option<checks::RoadMark>), usize>,
    /// The same pending numbers the plan shows, indexed by saved setup.
    pub setup_numbers: HashMap<Uuid, usize>,
    pub changes: Vec<LogLine>,
    /// The Timeline events that the note has: it links them, or What happened has a line for them.
    pub in_note: HashSet<String>,
    /// The place of the fight that Continue fight goes on with, if it is of this session.
    pub continues: Option<usize>,
    /// The fights of the session that started, the latest one first: the event and its run.
    pub fights: Vec<(usize, Uuid)>,
    /// The XP that the note's rewards give to the session.
    pub xp: Option<String>,
    pub(super) targets: Arc<Targets>,
}

/// The words of a note, for `Rows::read`.
pub(super) struct Words<'a, 'b> {
    pub session: Option<Uuid>,
    pub carried: FightLinks,
    pub path: Option<&'a Path>,
    pub headings: &'a Headings<'b>,
    pub linked: &'a [String],
}

/// The names of the campaign's fights and groups, and its saved runs.
#[derive(Clone, Copy)]
pub struct Files<'a> {
    pub(super) targets: &'a Arc<Targets>,
    pub(super) runs: &'a SavedRuns,
    pub(super) read: [Option<Revision>; 2],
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

/// The Logs that a task of the note can go to: one for each World entry that its `words` link.
/// Pair each choice with its Log. The scene's aliases belong to the menu, not the Log draft.
/// Its words start the line, without the names of a label (`[[Rowan]]: ...`).
pub fn scene_logs(
    words: &str,
    links: &[(Range<usize>, Destination)],
    session: &SceneSession,
    index: &ContentIndex,
) -> Vec<(String, SceneLog)> {
    let (mut found, mut line, mut end) = (Vec::new(), String::new(), 0);
    let mut labels = HashMap::<usize, Vec<&str>>::new();
    let mut aliases = HashSet::new();
    let mut names = HashMap::new();
    let ends = |c: char| c.is_whitespace() || ":;,-–—".contains(c);
    let mut own = String::new();
    // Links at the start with nothing but marks between them, up to a colon.
    let (mut label, mut read) = (0, 0);
    for (at, (range, _)) in links.iter().enumerate() {
        if !words[read..range.start].trim_matches(ends).is_empty() {
            break;
        }
        read = range.end;
        if words[read..].trim_start().starts_with(':') {
            label = at + 1;
        }
    }
    for (at, (range, to)) in links.iter().enumerate() {
        own += &words[end..range.start];
        line += &words[end..if at < label { range.start } else { range.end }];
        end = range.end;
        if let Destination::Object { id, path, .. } = to
            && let Some(at) = index.at_file(*id, path)
            && crate::world::edit::editable(&index.items[at], index)
        {
            let name = index.items[at].entry.name.as_str();
            let labels = labels.entry(at).or_insert_with(|| {
                found.push(at);
                *names.entry(name).or_insert(0) += 1;
                Vec::new()
            });
            let shown = words[range.clone()].trim();
            if !shown.is_empty() && shown != name && aliases.insert((at, shown)) {
                labels.push(shown);
            }
        }
    }
    own += &words[end..];
    line += &words[end..];
    if own.trim_matches(ends).is_empty() {
        line.clear();
    }
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let log = |at: usize| {
        let entry = &index.items[at].entry;
        let log = SceneLog {
            entry: entry.id,
            name: match names[entry.name.as_str()] {
                1 => entry.name.clone(),
                _ => format!("{} · {}", entry.name, entry.path),
            },
            words: line.trim_matches(ends).to_owned(),
            session: session.clone(),
        };
        let choice = match labels[&at].as_slice() {
            [] => log.name.clone(),
            labels => format!("{} · {}", labels.join(", "), log.name),
        };
        (choice, log)
    };
    found.into_iter().map(log).collect()
}

impl crate::sessions::PlanEntry {
    pub(super) fn is_fight_line(&self, targets: &Targets) -> bool {
        self.form().is_fight_line(|word| targets.knows(word))
    }
}

#[cfg(test)]
thread_local! {
    static PLAY_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn plays(
    book: &Book,
    session: Option<Uuid>,
) -> impl Iterator<Item = (&timeline::Event, usize, Uuid)> {
    book.of_session(session).filter_map(|(at, event)| {
        #[cfg(test)]
        PLAY_VISITS.set(PLAY_VISITS.get() + 1);
        Some((event, at, event.played_run()?))
    })
}

/// A carried run is attached to the link as inserted in this note. The run
/// keeps its own original choice. A later carry may put it on another line.
pub(super) type Carried = BTreeMap<Uuid, PlanPlace>;
pub(super) type FightLinks = Result<Carried, LinkFault>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LinkFault {
    /// At least one link may claim a setup here.
    Hidden(String),
    /// This note is a copy. Every claim still belongs to a different session.
    Elsewhere(String),
}

fn local_links(links: &FightLinks) -> Result<&Carried, &str> {
    static EMPTY: Carried = Carried::new();
    match links {
        Ok(links) => Ok(links),
        Err(LinkFault::Hidden(why)) => Err(why),
        Err(LinkFault::Elsewhere(_)) => Ok(&EMPTY),
    }
}

fn local<'a>(run: &'a SavedRunInfo, carried: &'a Carried) -> Option<&'a PlanPlace> {
    let original = run.plan.as_ref()?;
    if !original.has_line() {
        return Some(original);
    }
    run.id.and_then(|id| carried.get(&id)).or(Some(original))
}

impl PlanLink {
    pub(super) fn place(&self, session: Uuid) -> PlanPlace {
        PlanPlace {
            session,
            key: self.key.as_str().into(),
            copies: self.copies,
            single: self.single,
        }
    }

    pub(super) fn matches(&self, place: &PlanPlace) -> bool {
        self.holds(
            (self.key == place.key.as_ref()).then_some(place.copies),
            place.single,
        )
    }
}

type PlanKey = (Uuid, Option<Arc<str>>);

/// Index waiting runs once for this plan. A new setup here comes before a carried one.
#[derive(Default)]
pub(super) struct Paused<'a> {
    lines: HashMap<PlanKey, (&'a PlanPlace, Uuid, bool)>,
}

impl<'a> Paused<'a> {
    pub(super) fn new(session: Option<Uuid>, carried: &'a Carried, runs: &'a SavedRuns) -> Self {
        let here = session
            .into_iter()
            .flat_map(|id| runs.unfinished_from_plan(id));
        let here = here.filter_map(|run| Some((run, run.planned_line()?, false)));
        let earlier = carried.iter().filter_map(|(id, place)| {
            let run = runs.unique(*id)?;
            (run.planned_line().is_some()
                && run.standing == crate::encounter_run::Standing::Unfinished)
                .then_some((run, place, true))
        });
        let mut waiting = Self::default();
        for (run, place, inherited) in here.chain(earlier) {
            let Some(id) = run.id else { continue };
            if Some(place.session) != session || runs.duplicate_on_disk(id) {
                continue;
            }
            let value = (place, id, inherited);
            waiting
                .lines
                .entry((run.source, Some(place.key.clone())))
                .or_insert(value);
            if place.single {
                waiting.lines.entry((run.source, None)).or_insert(value);
            }
        }
        waiting
    }

    pub(super) fn at(&self, source: Uuid, link: &PlanLink) -> Option<Uuid> {
        let exact = self.lines.get(&(source, Some(link.key.as_str().into())));
        let sole = self.lines.get(&(source, None)).filter(|_| link.single);
        exact
            .into_iter()
            .chain(sole)
            .filter(|(place, _, _)| link.matches(place))
            .min_by_key(|(_, _, inherited)| *inherited)
            .map(|(_, id, _)| *id)
    }
}

/// Count by encounter before filtering out played fights. The last pending line of a
/// repeated encounter still needs its own key. A lone ordinary line can survive edits.
pub(super) fn fight_entries(
    found: &Headings<'_>,
    targets: &Targets,
) -> Vec<crate::sessions::PlanEntry> {
    let mut entries = plan_entries_in(found);
    let mut single = HashMap::new();
    for entry in &mut entries {
        if !entry.is_fight_line(targets) {
            continue;
        }
        for link in &mut entry.links {
            if let Some(id) = targets.occurrence_id(&targets.resolve(&link.name)) {
                single
                    .entry(id)
                    .and_modify(|one| *one = None)
                    .or_insert(Some(link));
            }
        }
    }
    for link in single.into_values().flatten() {
        link.single =
            link.mark.is_none() && crate::sessions::block_id(link.words.trim_end()).is_none();
    }
    entries
}

type Choices = HashMap<Uuid, HashMap<Arc<str>, usize>>;

/// A play from this plan takes its own line. Other plays can take only free lines.
#[derive(Default)]
pub(super) struct Played {
    started: HashSet<Uuid>,
    pub(super) counts: BTreeMap<Uuid, usize>,
    chosen: Choices,
    pending: Vec<(Uuid, String)>,
    continued: Choices,
    single: HashSet<Uuid>,
}

impl Played {
    fn unmatched(&self, id: &Uuid) -> bool {
        self.chosen.get(id).is_some_and(|keys| !keys.is_empty())
    }

    /// A later row can still match the play. Wait until every link has had its turn.
    pub(super) fn warning(&self) -> Option<String> {
        let (_, name) = self.pending.iter().find(|(id, _)| self.unmatched(id))?;
        Some(format!(
            "You played “{name}”. Continue if you still plan each open fight."
        ))
    }
}

fn played_in<'a>(
    starts: impl Iterator<Item = (&'a timeline::Event, usize, Uuid)>,
    session: Option<Uuid>,
    carried: &Carried,
    runs: &SavedRuns,
    carry: bool,
) -> Played {
    let mut played = Played::default();
    for (event, _, run) in starts {
        if carry && runs.unfinished_with_id(run).is_some() {
            continue;
        }
        played.started.insert(run);
        let mut files = runs.with_id(run);
        if let Some(file) = files.next()
            && files.all(|other| other.source == file.source && other.plan == file.plan)
        {
            let Some(place) = local(file, carried) else {
                *played.counts.entry(file.source).or_default() += 1;
                continue;
            };
            if !place.has_line() {
                continue;
            }
            let choices = if Some(place.session) == session {
                if place.single {
                    played.single.insert(file.source);
                }
                &mut played.chosen
            } else if event.session != session {
                &mut played.continued
            } else {
                // Playing round one elsewhere does not select a line in that plan.
                continue;
            };
            choices
                .entry(file.source)
                .or_default()
                .entry(place.key.clone())
                .and_modify(|n| *n = (*n).min(place.copies))
                .or_insert(place.copies);
        }
    }
    played
}

pub(super) fn finished_in(
    book: &Book,
    session: Uuid,
    carried: &Carried,
    runs: &SavedRuns,
) -> Played {
    let session = Some(session);
    played_in(plays(book, session), session, carried, runs, true)
}

/// Whether this plan line is still to come. Check the chosen lines first so a play without
/// a choice never takes a line twice.
pub(super) fn take_played(
    played: &mut Played,
    source: Option<Uuid>,
    link: &PlanLink,
    waiting: Option<Uuid>,
) -> bool {
    let Some(id) = source else {
        return true;
    };
    let copies = |choices: &Choices| choices.get(&id)?.get(link.key.as_str()).copied();
    // Start another fight on this row completes it even if an older setup remains.
    if link.holds(copies(&played.chosen), played.single.contains(&id)) {
        // Each link has its own key, even when the DM repeats an identical line.
        if let Some(keys) = played.chosen.get_mut(&id) {
            keys.remove(link.key.as_str());
        }
        return false;
    }
    if waiting.is_some() {
        return true;
    }
    if link.holds(copies(&played.continued), false) {
        return false;
    }
    if let Some(done) = played.counts.get_mut(&id).filter(|done| **done > 0) {
        *done -= 1;
        return false;
    }
    if played.unmatched(&id) {
        played.pending.push((id, link.name.clone()));
    }
    true
}

impl Rows {
    pub(super) fn read(
        note: &Words<'_, '_>,
        book: &Book,
        before: Option<Uuid>,
        files: Files<'_>,
        index: Option<&ContentIndex>,
    ) -> Self {
        let Files { targets, runs, .. } = files;
        let body = note.headings.body();
        let lines: Vec<&str> = body.split('\n').collect();

        let mut changes = Vec::new();
        for (source, line) in index.zip(note.path).into_iter().flat_map(|(i, p)| {
            let lines = i.world_changes(p).into_iter();
            lines.map(move |(source, line)| (&i.items[source].entry, line))
        }) {
            changes.push(LogLine {
                id: source.id,
                name: source.name.clone(),
                words: line.words(),
            });
        }

        // Confirm a travel check against the plan just before its own fight.
        let mut started: Vec<_> = plays(book, note.session)
            .filter(|(_, _, run)| Some(*run) != before)
            .collect();
        let mut matching = local_links(&note.carried).ok().map(|links| {
            let played = played_in(started.iter().copied(), note.session, links, runs, false);
            (played, Paused::new(note.session, links, runs))
        });
        // A group has one row, however often the plan links it.
        let mut groups = Vec::new();
        let mut hidden_days = HashSet::new();
        let mut read = |link: &PlanLink, scene: bool| {
            let name = &link.name;
            let (found, fight) = (targets.resolve(name), targets.has_fight(name));
            let waiting = if fight {
                let Some((played, paused)) = matching.as_mut() else {
                    if !scene
                        && link.mark.is_some()
                        && let Resolved::One(Target::Fight(at)) = found
                    {
                        hidden_days.insert(at);
                    }
                    return None;
                };
                let source = targets.occurrence_id(&found);
                let waiting = source.and_then(|id| paused.at(id, link));
                if scene || !take_played(played, source, link, waiting) {
                    return None;
                }
                waiting
            } else {
                if groups.contains(&found) {
                    return None;
                }
                None
            };
            let file = |target: &Target| targets.file(*target);
            let row = match &found {
                Resolved::One(target @ Target::Fight(at)) => {
                    (file(target).0.to_owned(), What::Fight(*at, None))
                }
                Resolved::One(target @ Target::Group(at)) => {
                    (file(target).0.to_owned(), What::Group(*at))
                }
                Resolved::Many(all) => {
                    let paths = all.iter().map(|target| file(target).1.to_owned());
                    (name.to_string(), What::Many(paths.collect(), !fight))
                }
                Resolved::None => return None,
            };
            if !fight {
                groups.push(found);
            }
            Some((row.0, row.1, waiting))
        };
        let mut list = Vec::new();
        let (mut seen, mut fights) = (HashMap::new(), HashMap::new());
        let mut free = HashSet::new();
        for entry in fight_entries(note.headings, targets) {
            let item = Item::read(&lines, entry.at);
            let id = item.id(&mut seen);
            let mut rows = Vec::new();
            // A task that does not start with a fight is a scene: the note shows it.
            let scene = entry.line.is_some() && !entry.is_fight_line(targets);
            let rest = planned_rest(entry.line.as_ref());
            rows.extend(rest.map(|rest| (rest.word().to_owned(), What::Rest(rest), None, None)));
            for link in entry.links {
                let Some((name, mut what, waiting)) = read(&link, scene) else {
                    continue;
                };
                if let What::Fight(_, day) = &mut what {
                    *day = link
                        .mark
                        .as_ref()
                        .and_then(|mark| mark.day_words(book, note.session));
                }
                rows.push((name, what, Some(link), waiting));
            }
            let moves = item_span(&lines, item.at).is_some();
            for (number, (name, what, link, waiting)) in rows.into_iter().enumerate() {
                let ordinal = if let What::Fight(at, _) = what {
                    let nth = fights.entry(at).or_insert(0usize);
                    *nth += 1;
                    *nth
                } else {
                    0
                };
                let place = link
                    .as_ref()
                    .zip(note.session)
                    .map(|(link, id)| link.place(id));
                let setup = match (&what, waiting) {
                    (_, Some(id)) => Setup::Waiting(id),
                    (What::Fight(at, _), None) if free.insert(*at) => Setup::FirstFree,
                    _ => Setup::Other,
                };
                list.push(Row {
                    ordinal,
                    setup,
                    place,
                    name,
                    what,
                    id: id.clone(),
                    number,
                    moves,
                    item: item.clone(),
                    link,
                });
            }
        }

        let mut planned = HashMap::new();
        let mut setup_numbers = HashMap::new();
        for (slot, row) in list.iter_mut().enumerate() {
            let target = match row.what {
                What::Fight(at, _) => {
                    if fights[&at] == 1 {
                        row.ordinal = 0;
                    }
                    if let Some(run) = row.paused() {
                        setup_numbers.insert(run, row.ordinal);
                    }
                    Target::Fight(at)
                }
                What::Group(at) => Target::Group(at),
                _ => continue,
            };
            planned.entry((target, None)).or_insert(slot);
            if let Some(mark) = row.link.as_ref().and_then(|link| link.mark.as_ref()) {
                planned.entry((target, Some(mark.clone()))).or_insert(slot);
            }
        }
        let last = book.shape().last_play;
        let continues = started
            .iter()
            .find_map(|&(_, at, run)| (Some(run) == last).then_some(at));
        started.sort_by_key(|(event, at, _)| std::cmp::Reverse((event.played_order, *at)));
        let fights = started.into_iter().map(|(_, at, run)| (at, run));
        Self {
            list,
            carried: Some(note.carried.clone()),
            unmatched: matching.as_ref().and_then(|(played, _)| played.warning()),
            hidden_days,
            started: matching
                .map(|(played, _)| played.started)
                .unwrap_or_default(),
            planned,
            setup_numbers,
            changes,
            in_note: note.linked.iter().cloned().collect(),
            continues,
            fights: fights.collect(),
            xp: None,
            targets: targets.clone(),
        }
    }

    pub fn has_invalid_fight_links(&self) -> bool {
        self.carried.as_ref().is_some_and(Result::is_err)
    }

    pub fn fight_warning(&self) -> Option<(&'static str, &str)> {
        Some(match self.carried.as_ref()? {
            Err(LinkFault::Hidden(why)) => ("Planned fights are hidden", why),
            Err(LinkFault::Elsewhere(why)) => ("Fight links for another session", why),
            Ok(_) => ("Check the plan", self.unmatched.as_deref()?),
        })
    }

    pub(super) fn fight_problem(&self) -> Option<&str> {
        local_links(self.carried.as_ref()?).err()
    }

    pub(super) fn local<'a>(&'a self, run: &'a SavedRunInfo) -> Option<&'a PlanPlace> {
        local(run, local_links(self.carried.as_ref()?).ok()?)
    }

    /// One line per check for a fight. A group has one row in the whole plan.
    fn planned_row(&self, found: Target, mark: Option<&checks::RoadMark>) -> Option<&Row> {
        let mark = mark.filter(|_| matches!(found, Target::Fight(_)));
        let slot = *self.planned.get(&(found, mark.cloned()))?;
        self.list.get(slot)
    }

    pub fn offer(&self, name: &str, mark: &checks::RoadMark) -> Option<checks::Offer> {
        match self.targets.resolve(name) {
            Resolved::None => None,
            Resolved::One(found) => self.in_plan(found, Some(mark)).map(checks::Offer::One),
            Resolved::Many(all) => {
                let choices = all
                    .into_iter()
                    .filter_map(|found| {
                        let in_plan = self.in_plan(found, Some(mark))?;
                        let group = matches!(found, Target::Group(_));
                        let file = self.targets.add_file(found);
                        Some((checks::Picked { group, file }, in_plan))
                    })
                    .collect::<Vec<_>>();
                (!choices.is_empty()).then_some(checks::Offer::Choose(choices))
            }
        }
    }

    pub fn plans(&self, name: &str, mark: Option<&checks::RoadMark>) -> Option<bool> {
        self.in_plan(*self.targets.resolve(name).one()?, mark)
    }

    fn in_plan(&self, found: Target, mark: Option<&checks::RoadMark>) -> Option<bool> {
        if self.fight_problem().is_some() && matches!(found, Target::Fight(_)) {
            return None;
        }
        Some(self.planned_row(found, mark).is_some())
    }

    pub fn check_key(&self, name: &str, mark: &checks::RoadMark) -> Option<String> {
        let found = *self.targets.resolve(name).one()?;
        let row = self.planned_row(found, Some(mark))?;
        Some(row.id.key(row.number))
    }

    pub fn retry_key(&self, plan: &Plan<'_>, line: &PlanRetry) -> Option<String> {
        // A retry has no saved setup. Even a sole link must still be the one the DM chose.
        let place = PlanPlace {
            session: line.session,
            key: line.key.clone(),
            copies: line.copies,
            single: false,
        };
        let row = self.list.iter().find(|row| {
            matches!(row.what, What::Fight(at, _) if plan.fights[at].id == line.encounter)
                && row.holds(Some(&place))
        })?;
        Some(row.id.key(row.number))
    }

    /// Freeze the first free line before starting a fight outside the plan.
    /// If every line is reserved, remember that the play took none of them.
    pub(super) fn first_free(&self, at: usize, session: Uuid) -> Option<PlanPlace> {
        if let Some(line) = self.fight_line(Some(at), None) {
            return Some(line.place(session));
        }
        self.list
            .iter()
            .any(|row| matches!(row.what, What::Fight(i, _) if i == at))
            .then(|| PlanPlace::outside(session))
    }

    /// Insertion looks for the first pending fight, even one with a setup.
    /// A run needs its chosen line or, without a choice, the first free one.
    pub(super) fn fight_line(
        &self,
        fight: Option<usize>,
        place: Option<&PlanPlace>,
    ) -> Option<&PlanLink> {
        let planned = |row: &&Row| match row.what {
            What::Fight(at, _) => fight.is_none_or(|fight| fight == at && row.holds(place)),
            _ => false,
        };
        self.list.iter().find(planned)?.link.as_ref()
    }
}

/// What the plan and the screen tile show for a line that plans a fight.
pub struct PlannedFight<'a> {
    pub name: String,
    pub place: Option<PlanPlace>,
    pub words: String,
    pub strong: Vec<Range<usize>>,
    pub members: std::borrow::Cow<'a, [crate::difficulty::Member]>,
    /// The open run or the paused run of this line. Without one, the line starts a new fight.
    pub open: Option<&'a OpenFight>,
    pub saved: Option<&'a SavedRunInfo>,
}

/// The roster is the one that Start will use. Resume keeps its own state. The open run belongs to
/// its chosen line or the first free line until the run has its event. A paused run with an
/// event in this session belongs to that event, so the line starts a new fight.
pub fn planned_fight<'a>(
    rows: &Rows,
    row: &Row,
    (at, day): (usize, Option<&str>),
    plan: &'a Plan<'_>,
) -> PlannedFight<'a> {
    use std::borrow::Cow;
    let (fight, name) = (&plan.fights[at], row.name.clone());
    let here = |run: Option<&SavedRunInfo>| row.holds(run.and_then(|run| rows.local(run)));
    let open = plan.open_fight.as_ref();
    let open = open.filter(|open| open.planned == Some(at) && here(plan.saved_runs.open()));
    let elsewhere = plan.saved_runs.open().filter(|_| open.is_none());
    let saved = row
        .paused()
        .and_then(|id| plan.saved_runs.unique(id))
        .filter(|saved| saved.source == fight.id && here(Some(saved)))
        .or_else(|| {
            fight
                .saved
                .as_ref()
                .filter(|saved| saved.plan.is_none() && here(Some(saved)))
        });
    let saved = saved.filter(|saved| elsewhere.is_none_or(|run| run.path != saved.path));
    let has_event = |run: &SavedRunInfo| run.id.is_some_and(|id| rows.started.contains(&id));
    let saved = saved.filter(|saved| !has_event(saved));
    let draft = (plan.draft_fight)(fight.id);
    let mut words = if draft.is_some() {
        "Draft · ".to_owned()
    } else {
        String::new()
    };
    let mut strong = Vec::new();
    if let Some(open) = open {
        words = format!("{} · {}", timeline::Kind::Encounter.word(), open.words);
    } else if let Some(saved) = saved {
        words.push_str(&saved.state_words(true));
    } else {
        let (summary, difficulty) = match &draft {
            Some(draft) => (&draft.summary, &draft.difficulty),
            None => (&fight.summary, &fight.difficulty),
        };
        // The difficulty is before the creatures, so a narrow row cuts them first.
        let day = day.filter(|day| !day.is_empty());
        words.extend(day.into_iter().flat_map(|day| [day, " · "]));
        for (part, is_word) in difficulty.parts().iter().flatten() {
            if *is_word {
                strong.push(words.len()..words.len() + part.len());
            }
            words.push_str(part);
        }
        if !words.is_empty() && !words.ends_with(" · ") {
            words.push_str(" · ");
        }
        words.push_str(&summary.text());
        words.truncate(words.trim_end_matches(" · ").len());
    }
    let (name, members) = match draft {
        Some(draft) => (draft.name, Cow::Owned(draft.summary.members)),
        None => (name, Cow::Borrowed(fight.summary.members.as_slice())),
    };
    let name = match row.ordinal {
        0 => name,
        n => format!("{n} · {name}"),
    };
    PlannedFight {
        name,
        place: row.place.clone(),
        words,
        strong,
        members,
        open,
        saved,
    }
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
    body: Result<(String, FightLinks), PlayedFault>,
    snapshot: Option<Snapshot>,
}

/// Two files have the id of one session, so only the DM can say which is its note.
pub(super) fn two_files(path: &Path, also: &[PathBuf], root: Option<&Path>) -> String {
    let files = std::iter::once(path).chain(also.iter().map(PathBuf::as_path));
    let files = files
        .map(|path| relative_to(path, root))
        .collect::<Vec<_>>();
    format!(
        "Two files claim this session’s note: {}.",
        files.join(" and ")
    )
}

impl Watched {
    fn look(
        note: &Note,
        campaign: Option<&Campaign>,
        folder: Option<&Path>,
    ) -> Result<(String, FightLinks), PlayedFault> {
        let text = read_plan_file(note, campaign, folder)?;
        let text = splat_content_ui::note_editor::normalise_line_endings(&text);
        Ok((
            crate::sessions::body_of(&text).to_owned(),
            super::carry::fights(&text, note.id, relative_to(&note.path, folder)),
        ))
    }
}

/// A sync can change the campaign or the session at this path between folder scans.
/// Keep the original bytes for comparison with the open draft.
pub(super) fn read_plan_file(
    note: &Note,
    campaign: Option<&Campaign>,
    folder: Option<&Path>,
) -> Result<String, PlayedFault> {
    let path = &note.path;
    let root = campaign.map(|campaign| campaign.path.as_path());
    if !note.also.is_empty() {
        return Err(PlayedFault {
            words: two_files(path, &note.also, root),
            next: "Merge the notes and keep one copy in the campaign.",
        });
    }
    let fault = |words| PlayedFault {
        words,
        next: "Check the file, then open it in Session.",
    };
    if let Some(campaign) = campaign {
        campaign
            .files_in(folder.unwrap_or(&campaign.path))
            .check_note(path)
            .map_err(fault)?;
    }
    let name = || relative_to(path, root);
    let text = std::fs::read_to_string(path).map_err(|error| {
        let why = splat_content::file_fault::cause(&error);
        fault(format!(
            "Splat cannot read this session’s note, {}: {why}",
            name()
        ))
    })?;
    let disk = crate::sessions::parse_note(path, &text);
    if disk.is_none_or(|disk| disk.id != note.id) {
        return Err(fault(format!(
            "Splat cannot read the properties of this session’s note, {}.",
            name()
        )));
    }
    Ok(text)
}

#[derive(PartialEq)]
struct RowsKey {
    words: u64,
    book: Revision,
    unreadable: bool,
    files: [Option<Revision>; 2],
    index: Option<u64>,
}

/// How a played fight ended, or why its run cannot be read.
pub type FightEnd = Rc<Result<FightSummary, (Tone, String)>>;

/// The plan's reads: the notes that are not open, and the rows of each note.
#[derive(Default)]
pub(super) struct Reads {
    notes: HashMap<Uuid, Watched>,
    rows: HashMap<Uuid, (RowsKey, Rc<Rows>)>,
    pub(super) fight: Option<(Uuid, Revision, FightEnd)>,
}

impl Reads {
    /// A session was chosen or files were written: read each note that is not open again.
    pub(super) fn forget(&mut self) {
        self.notes.clear();
        self.rows.clear();
    }
}

/// The words of the Scene field, by session. A field that closes keeps its words.
#[derive(Default)]
pub(super) struct SceneDrafts {
    open: Option<Uuid>,
    words: BTreeMap<Uuid, String>,
    // Both histories use the ticket of Add. Only a successful Undo of Create
    // invalidates the link. A new file of the same name cannot inherit it.
    created: HashMap<String, CreatedLink>,
    removed: HashMap<ResultOrder, (String, Arc<str>)>,
}

struct CreatedLink {
    file: Uuid,
    submissions: HashMap<ResultOrder, Arc<str>>,
}

pub(super) type SceneBackup<'a> = (Option<(Uuid, &'a str)>, &'a BTreeMap<Uuid, String>);

impl SceneDrafts {
    pub(super) fn line(&self) -> Option<(Uuid, &str)> {
        let (id, words) = self.words.get_key_value(&self.open?)?;
        Some((*id, words))
    }

    pub(super) fn set_words(&mut self, words: String) {
        if let Some(id) = self.open {
            self.write(id, words);
        }
    }

    fn write(&mut self, id: Uuid, words: String) {
        match words.is_empty() {
            true => self.words.remove(&id),
            false => self.words.insert(id, words),
        };
    }

    pub(super) fn park(&mut self) {
        self.open = None;
    }

    pub(super) fn select(&mut self, session: Option<Uuid>) {
        self.open = session.filter(|id| self.words.contains_key(id));
    }

    pub(super) fn open(&mut self, id: Uuid) {
        self.open = Some(id);
    }

    /// `id` is a new note. It takes the words of `missing`, the note it replaces.
    pub(super) fn recreated(&mut self, missing: Option<Uuid>, id: Uuid) {
        if let Some(words) = missing.and_then(|missing| self.words.remove(&missing)) {
            self.words.insert(id, words);
        }
        self.select(Some(id));
    }

    /// The words that are not a scene yet, by session.
    pub(super) fn texts(&self) -> impl Iterator<Item = (Uuid, &str)> {
        self.words.iter().map(|(id, words)| (*id, &**words))
    }

    pub(super) fn restore(
        &mut self,
        active: Option<(Uuid, String)>,
        words: BTreeMap<Uuid, String>,
    ) {
        self.words = words;
        self.open = active.map(|(id, words)| {
            self.words.insert(id, words);
            id
        });
    }

    pub(super) fn backup(&self) -> Option<SceneBackup<'_>> {
        (!self.words.is_empty()).then(|| (self.line(), &self.words))
    }
}

/// The row that the next draw brings into view.
#[derive(Clone, Debug, PartialEq)]
pub enum Reveal {
    /// Show an event or a link in the note, identified by RowId::key.
    Row(String),
    /// Show the row and give it the keyboard.
    Focus(String),
    /// `Focus` for the first row of this encounter or group.
    File(Uuid),
    /// The action of the exact line that opened the editor on a save conflict.
    Retry(PlanRetry),
    /// The main action of the line that a travel check added.
    Check(String, checks::RoadMark),
    Added,
    AfterRemoval(usize),
}

/// The view of the open plan. A change of session starts a new one.
#[derive(Default)]
pub struct Scenes {
    pub show_changes: bool,
    pub show_log: bool,
    /// The Scene field takes the keyboard on its next draw.
    pub focus_now: bool,
    /// The open event or item link, identified by RowId::key.
    pub open: Option<String>,
    pub reveal: Option<Reveal>,
    /// Events opens: the page starts at its first row.
    pub opens: bool,
}

impl Sessions {
    /// The number of the words of `note` as they are now, in its open draft or its file. Other
    /// words have another number. A file is read once at each disk check.
    pub(super) fn words_revision(&mut self, id: Uuid) -> u64 {
        if let Some(draft) = self.session_draft(id) {
            return draft.revision();
        }
        let check = self.disk_checks;
        let Some(&at) = self.note_places().get(&id) else {
            self.reads.notes.remove(&id);
            return 0;
        };
        let note = &self.notes[at];
        let kept = self.reads.notes.get_mut(&id);
        let kept = kept.filter(|kept| kept.path == note.path && kept.also == note.also);
        if let Some(kept) = &kept
            && kept.check == check
        {
            return kept.read;
        }
        let body = Watched::look(note, self.campaign.as_ref(), self.folder.as_deref());
        if let Some(kept) = kept.filter(|kept| kept.body == body) {
            kept.check = check;
            return kept.read;
        }
        let read = splat_content_ui::note_draft::next_revision();
        let watched = Watched {
            path: note.path.clone(),
            also: note.also.clone(),
            check,
            read,
            body,
            snapshot: None,
        };
        self.reads.notes.insert(id, watched);
        read
    }

    /// The words that `words_revision` numbered. No fault: the note is gone.
    pub(super) fn words_of(&self, note: Uuid) -> Result<&str, Option<&PlayedFault>> {
        if let Some(draft) = self.draft.as_ref().filter(|_| self.selected == Some(note)) {
            return Ok(draft.body.as_str());
        }
        let read = self.reads.notes.get(&note).ok_or(None)?;
        read.body
            .as_ref()
            .map(|(text, _)| text.as_str())
            .map_err(Some)
    }

    /// The words of a note that is not open, for a reader that keeps its place. A file that is
    /// gone has none.
    pub(super) fn read_snapshot(&mut self, note: Uuid) -> Option<Snapshot> {
        self.words_revision(note);
        let kept = self.reads.notes.get_mut(&note)?;
        let (body, _) = kept.body.as_ref().ok()?;
        let read = || splat_content_ui::note_draft::NoteBody::new(body).snapshot();
        Some(kept.snapshot.get_or_insert_with(read).clone())
    }

    pub(super) fn session_draft(&mut self, note: Uuid) -> Option<&mut Draft> {
        self.draft.as_mut().filter(|_| self.selected == Some(note))
    }

    /// A link update or reward checked this note's campaign while the note was closed.
    pub(super) fn read_note_again(&mut self, note: Uuid, path: &Path) {
        if self.gv_note_of(note).is_some_and(|note| note.path == path) {
            self.read_checked_file(path);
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
        let key = RowsKey {
            words: self.words_revision(note),
            book: book.session_revision(note),
            unreadable: book.unreadable().is_some(),
            files: files.read,
            index: index.map(ContentIndex::generation),
        };
        if let Some((kept, rows)) = self.reads.rows.get(&note)
            && *kept == key
        {
            return Ok(rows.clone());
        }
        let body = match self.words_of(note) {
            Ok(body) => body,
            Err(Some(fault)) => return Err(fault.clone()),
            Err(None) => return Ok(Rc::default()),
        };
        let draft = self.draft.as_ref().filter(|_| self.selected == Some(note));
        let (headings, linked, path, carried);
        match draft {
            Some(draft) => {
                headings = draft.body.headings();
                linked = draft.body.mentions().to_vec();
                path = Some(draft.path.as_path());
                let file = self.relative_file(&draft.path);
                carried = super::carry::fights(draft.header(), note, file);
            }
            None => {
                headings = Arc::new(crate::sessions::headings(body));
                linked = timeline::referenced_ids(body);
                let read = &self.reads.notes[&note];
                path = Some(read.path.as_path());
                carried = read.body.as_ref().map_err(Clone::clone)?.1.clone();
            }
        }
        let words = Words {
            session: Some(note),
            carried,
            path,
            headings: &headings,
            linked: &linked,
        };
        let mut rows = Rows::read(&words, book, None, files, index);
        let happened = headings.section_text(crate::sessions::WHAT_HAPPENED);
        let written = happened.map(|words| super::evening::written(book, note, &words));
        rows.in_note.extend(written.into_iter().flatten());
        if key.unreadable {
            rows.continues = None;
        }
        let (xp, fights) = xp_in_note(body, &|id| book.is_played_fight(id));
        if fights > 0 {
            let fights = crate::design::count(fights, "fight", "fights");
            let xp = crate::encounter_run::grouped_number(xp);
            rows.xp = Some(format!("XP this session: {xp} for {fights}."));
        }
        let rows = Rc::new(rows);
        self.reads.rows.insert(note, (key, rows.clone()));
        Ok(rows)
    }

    /// Keep the rows the DM acted on, even if a disk check replaces them while the
    /// session question is open. Recheck the file when the fight would actually open.
    pub fn planned_fight_check(
        &self,
        session: Uuid,
    ) -> impl FnOnce(&mut Sessions) -> Result<(), String> + use<> {
        let rows = self.reads.rows.get(&session).map(|(_, rows)| rows.clone());
        move |sessions| {
            let shown = rows
                .as_ref()
                .and_then(|rows| local_links(rows.carried.as_ref()?).ok());
            sessions.check_planned_fight(session, shown)
        }
    }

    fn check_planned_fight(
        &mut self,
        session: Uuid,
        shown: Option<&Carried>,
    ) -> Result<(), String> {
        let &at = self
            .note_places()
            .get(&session)
            .ok_or("This session’s note is gone.")?;
        let note = &self.notes[at];
        let read = Watched::look(note, self.campaign.as_ref(), self.folder.as_deref());
        let links = read
            .as_ref()
            .map_err(|fault| fault.words.as_str())
            .and_then(|(_, links)| local_links(links));
        if links.is_ok_and(|now| Some(now) == shown) {
            return Ok(());
        }
        let file = self.relative_file(&note.path);
        // Follow the selection before the page assigns its refusal to a missing note.
        self.last_check = None;
        self.scan_folder();
        let next = if self.selected == Some(session) && self.gv_conflict() {
            "Resolve the note conflict in Session."
        } else {
            "Check the plan again."
        };
        Err(links
            .err()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("The fight links in {file} changed. {next}")))
    }

    pub fn return_to_fight(&mut self, line: PlanRetry) {
        if self.selected != Some(line.session) || !self.panel_available() {
            self.acts
                .refuse("Open the session and choose the fight in Events.");
            return;
        }
        if !self.agenda_open() {
            self.toggle_agenda();
        }
        self.scenes.reveal = Some(Reveal::Retry(line));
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

    pub fn plan_with_count(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&ContentIndex>,
    ) -> (usize, Rc<Rows>) {
        let events = book.shape().of_session(self.selected).len();
        let rows = self.open_plan(book, plan, index);
        (events + rows.list.len(), rows)
    }

    pub fn gv_played(&mut self) -> Option<Uuid> {
        match self.played_session() {
            super::Played::Session(played) => Some(played),
            _ => None,
        }
    }

    /// The event or link that is open in the plan, by `RowId::key`.
    pub fn open_plan_row(&self) -> Option<&str> {
        self.scenes.open.as_deref()
    }

    pub fn plan_view(&mut self) -> &mut Scenes {
        &mut self.scenes
    }

    pub fn toggle_row(&mut self, key: String) {
        let open = (self.scenes.open.as_ref() != Some(&key)).then_some(key);
        self.scenes.show_log = false;
        self.scenes.reveal = open.clone().map(Reveal::Row);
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
            use splat_campaign::file_batch::Print;
            use splat_combat::encounter_run as runs;
            let error = |why| (Tone::Error, why);
            let missing = || error("The run folder is not available.".to_owned());
            let folder = plan.run_directory.as_deref().zip(self.campaign_id());
            let (directory, campaign) = folder.ok_or_else(missing)?;
            let path = plan.saved_runs.resolve(directory, run);
            let path = path.map_err(|fault| match fault {
                FindRunFault::Folder(folder) => error(folder.message()),
                FindRunFault::File(why) => (Tone::Warning, why),
            })?;
            let bytes = runs::read_saved_bytes(&path).map_err(error)?;
            let saved = runs::reopen_file(&path, &bytes, campaign).map_err(|why| {
                let why = why.trim_end_matches('.');
                error(format!(
                    "{why}. Fix the file, then press F5 to reload the saved fights."
                ))
            })?;
            let seen = plan.saved_runs.at(&path).and_then(|row| row.seen);
            if seen.is_some_and(|seen| Print::of(&bytes) != seen) {
                let name = splat_content::file_fault::shown(&path);
                let why = format!("{name} changed. Press F5 to reload the saved fights.");
                return Err((Tone::Warning, why));
            }
            Ok(saved.state.summary(saved.id, &saved.spent_inspiration))
        };
        let summary = Rc::new(read());
        self.reads.fight = Some((run, listing, summary.clone()));
        summary
    }

    /// One change of the words of `note`, through its open draft or a draft of its own, which
    /// must save.
    pub(super) fn write_note(
        &mut self,
        note: Uuid,
        change: impl FnOnce(&str) -> Result<String, ActFault>,
    ) -> Result<NoteUndo, ActFault> {
        self.with_note(note, |draft| draft.apply(note, change))
    }

    pub(super) fn swap_note(&mut self, undo: &mut NoteUndo) -> Result<(), String> {
        *undo = self
            .with_note(undo.note, |draft| undo.undo(draft))
            .map_err(|fault| fault.words().to_owned())?;
        Ok(())
    }

    /// A change of the open plan with its result and Undo, or why nothing changed.
    fn change_plan(
        &mut self,
        [said, undo, not_done]: [String; 3],
        change: impl FnOnce(&str) -> Option<String>,
    ) {
        let Some(note) = self.selected else { return };
        match self.write_note(note, |body| change(body).ok_or(ActFault::LineChanged)) {
            Ok(act) => self.note_done(said, undo, Redo::NoWords, act),
            Err(ActFault::LineChanged) => self
                .acts
                .refuse(format!("{not_done} Its plan line changed. Try again.")),
            Err(fault) => self.acts.refuse(format!("{not_done} {}", fault.words())),
        }
    }

    pub fn add_event(&mut self, entry: timeline::Insertion<'_>, book: &mut Book, runs: &SavedRuns) {
        let id = match book.insert(entry, self.selected) {
            Ok(id) => id,
            Err(why) => return self.acts.refuse(why),
        };
        let to = self.added_to_name(self.selected);
        book.record_added(&id, to.as_deref(), runs);
        book.offer_full_hp(&id);
        self.scenes.open = None;
        self.scenes.reveal = Some(Reveal::Focus(id));
    }

    pub fn remove_event(&mut self, id: &str, book: &mut Book, slot: usize) {
        if book.remove(id, self.mentioning(id)) {
            self.scenes.open = None;
            self.scenes.reveal = Some(Reveal::AfterRemoval(slot));
        }
    }

    /// The Scene field of `session`, and its words.
    pub fn scene_field(&self) -> Option<(Uuid, &str)> {
        let open = self.scene_drafts.open;
        let words = self.scene_drafts.line().map_or("", |(_, words)| words);
        open.filter(|_| open == self.selected)
            .map(|open| (open, words))
    }

    /// The page cannot show the field if either the folder or the note is unavailable.
    pub fn lost_scene(&self, session: Uuid) -> Option<&str> {
        let words = self.scene_drafts.words.get(&session)?;
        (self.folder_missing() || self.place_of(session).is_none()).then_some(words)
    }

    pub fn scene_owner_name(&self, session: Uuid) -> Option<String> {
        self.gv_name_of(session)
            .or_else(|| self.folder_read.last_file(session))
    }

    pub fn drop_lost_scene(&mut self, session: Uuid, seen: &str) -> Option<(Uuid, String)> {
        // A failed scan cannot confirm that the owner is gone.
        let same = !self.folder_missing() && self.lost_scene(session) == Some(seen);
        same.then(|| self.scene_drafts.words.remove_entry(&session))?
    }

    /// False when the session has newer words.
    pub fn put_scene_back(&mut self, (session, words): (Uuid, String)) -> bool {
        use std::collections::btree_map::Entry;
        match self.scene_drafts.words.entry(session) {
            Entry::Occupied(kept) => kept.get() == &words,
            Entry::Vacant(slot) => {
                slot.insert(words);
                true
            }
        }
    }

    pub fn open_scene_field(&mut self) {
        if let Some(id) = self.selected {
            self.scene_drafts.open(id);
            self.scenes.focus_now = true;
        }
    }

    pub fn type_scene(&mut self, session: Uuid, words: String) {
        if self.scene_drafts.open == Some(session) {
            self.scene_drafts.set_words(words);
        }
    }

    pub fn close_scene_field(&mut self) {
        self.scene_drafts.park();
    }

    pub fn created_scene_link(&mut self, file: Uuid, link: &str) {
        for (_, target) in crate::world::links_in(link) {
            self.scene_drafts.created.insert(
                target,
                CreatedLink {
                    file,
                    submissions: HashMap::new(),
                },
            );
        }
    }

    pub(super) fn check_scene_redo(&self, order: ResultOrder) -> Result<(), (String, Arc<str>)> {
        if let Some((name, text)) = self.scene_drafts.removed.get(&order) {
            return Err((
                format!(
                    "Undo removed “{name}”. Copy the scene and repair the link before adding it again."
                ),
                text.clone(),
            ));
        }
        Ok(())
    }

    /// The scene can be parked while the DM takes back the note that its picker created.
    pub fn undo_scene_link(&mut self, file: Uuid, scene: &crate::world::files::SceneLink) {
        let drafts = &mut self.scene_drafts;
        for (target, made) in drafts.created.extract_if(|_, made| made.file == file) {
            for (ticket, words) in made.submissions {
                drafts.removed.insert(ticket, (target.clone(), words));
            }
        }
        if let Some((id, words)) = self.scene_drafts.words.get_key_value(&scene.session)
            && scene.matches(*id, words)
        {
            self.scene_drafts.write(*id, scene.before.clone());
        }
    }

    /// The words of the Scene field of `session` become a scene, and the field is ready for the
    /// next.
    pub fn add_typed_scene(&mut self, session: Uuid) {
        if self.folder_missing() {
            return;
        }
        let field = self.scene_field().filter(|(owner, _)| *owner == session);
        let words = field.map(|(_, words)| words.trim().to_owned());
        let Some(words) = words.filter(|words| !words.is_empty()) else {
            return;
        };
        if self.add_scene(&words) {
            self.scene_drafts.set_words(String::new());
            self.scenes.focus_now = true;
        }
    }

    /// A task in the plan for a rest of the party. **Events** shows it as a row.
    pub fn plan_rest(&mut self, rest: timeline::Kind) {
        let name = rest.word().to_lowercase();
        let (said, undo) = (format!("Planned a {name}."), format!("Undo plan {name}"));
        match self.insert_planned(said, undo, Redo::NoWords, |body| {
            add_scene(body, rest.word())
        }) {
            Ok(()) => self.scenes.reveal = Some(Reveal::Added),
            Err(why) => {
                let why = format!("The {name} was not planned. {why}");
                self.acts.refuse(why);
            }
        }
    }

    pub fn add_scene(&mut self, words: &str) -> bool {
        let name = plain_links(words);
        let said = format!("Added scene “{name}”.");
        let undo = format!("Undo add scene “{name}”");
        let added = self.insert_planned(said, undo, Redo::retry(words), |body| {
            add_scene(body, words)
        });
        if let Err(why) = &added {
            self.acts.refuse(format!("“{name}” was not added. {why}"));
            return false;
        }
        let text: Arc<str> = words.into();
        if let Some(session) = self.selected
            && let Some(step) = self.acts.of(session)
        {
            for (_, target) in crate::world::links_in(words) {
                if let Some(link) = self.scene_drafts.created.get_mut(&target) {
                    link.submissions.insert(step.id, text.clone());
                }
            }
        }
        true
    }

    /// A rest of the party ticks its reminder in the plan. The error says why it did not.
    pub fn complete_rest(&mut self, session: Uuid, rest: &str) -> Result<Option<NoteUndo>, String> {
        let unchecked = |why: &str| format!("Splat could not check “{rest}” in the plan. {why}");
        let Some(&at) = self.note_places().get(&session) else {
            return Err(unchecked(ActFault::Missing.words()));
        };
        let note = &self.notes[at];
        let text = read_plan_file(note, self.campaign.as_ref(), self.folder.as_deref())
            .map_err(|fault| unchecked(&fault.words))?;
        let text = splat_content_ui::note_editor::normalise_line_endings(&text);
        let words = match self.session_draft(session) {
            Some(draft) if draft.unsaved() => draft.body.as_str(),
            _ => crate::sessions::body_of(&text),
        };
        let mut tasks = crate::sessions::plan_lines(words).into_iter().flatten();
        let task = tasks.find(|task| !task.done && task.words == rest);
        let Some(task) = task else { return Ok(None) };
        let line = ticked(&task.line, true);
        let done = self.with_note(session, |draft| {
            draft.insert(session, |text| {
                change_line(text, task.at, &task.line, &line).ok_or(ActFault::LineChanged)
            })
        });
        let name = self.gv_name_of(session);
        done.map(Some).map_err(|fault| {
            let why = fault.words_of(name.as_deref());
            format!("“{rest}” is not ticked in the plan. {why}")
        })
    }

    /// The Undo of a rest takes its tick back, and Redo ticks it again.
    pub fn swap_rest_tick(&mut self, tick: &mut NoteUndo, rest: &str) -> Result<(), String> {
        let name = self.gv_name_of(tick.note);
        let swapped = self.with_note(tick.note, |draft| tick.undo(draft));
        *tick = swapped.map_err(|fault| {
            let why = fault.words_of(name.as_deref());
            format!("The plan keeps “{rest}” as it is. {why}")
        })?;
        Ok(())
    }

    pub fn remove_row(&mut self, row: &Row) {
        let name = &row.name;
        let words = [
            format!("Removed “{name}” from the plan."),
            format!("Undo remove {name}"),
            format!("“{name}” was not removed."),
        ];
        self.change_plan(words, |body| match &row.link {
            Some(link) => link.stands_in(body).then(|| unlink(body, link)),
            None => row.item.taken_out(body),
        });
    }

    /// The stamp of a Log line that is written from the note of `session`.
    pub fn scene_session(&mut self, session: Uuid) -> Option<SceneSession> {
        let link = self.link_to(session)?;
        Some(SceneSession { id: session, link })
    }

    fn removable_run<'a>(
        &self,
        target: &RunTarget,
        book: &Book,
        plan: &'a Plan<'_>,
    ) -> Result<&'a SavedRunInfo, String> {
        if target.id.is_some() && target.id == book.open_id() {
            return Err("Close this fight first.".into());
        }
        let campaign = self.campaign_id().ok_or("Open the campaign first.")?;
        target.verify(plan.saved_runs, plan.run_directory.as_deref(), campaign)
    }

    pub fn run_deletion(
        &mut self,
        target: &RunTarget,
        book: &Book,
        plan: &Plan<'_>,
    ) -> Option<NoteDeletion> {
        let run = self.removable_run(target, book, plan);
        run.and_then(DeletedRun::plan)
            .map_err(|why| self.acts.refuse(why))
            .ok()
    }

    pub fn delete_run(
        &mut self,
        target: &RunTarget,
        deletion: &NoteDeletion,
        book: &Book,
        plan: &Plan<'_>,
    ) {
        let run = self.removable_run(target, book, plan);
        let deleted = match run.and_then(|run| DeletedRun::delete(run, deletion)) {
            Ok(deleted) => deleted,
            Err(why) => return self.acts.refuse(why),
        };
        self.asks.push(Ask::ReadRuns);
        let order = crate::design::ResultOrder::step(crate::design::HasUndo::Now);
        let words = deleted.message();
        let label = deleted.undo();
        let held = Rc::new(std::cell::RefCell::new(Some(deleted)));
        let target = target.clone();
        self.acts.swap_at(
            order,
            target.path.display().to_string(),
            words,
            label,
            crate::design::acts::Redo::NoWords,
            move |sessions| {
                if sessions.run_undo.is_some() {
                    return Err("Wait for the saved fight to finish changing.".into());
                }
                sessions.acts.wait(order);
                sessions.run_undo = Some(RunUndo {
                    order,
                    target: target.clone(),
                    held: held.clone(),
                });
                sessions.asks.push(Ask::ReadRuns);
                Ok(())
            },
        );
        if let Some(session) = self.selected {
            self.acts.owned_by(session);
        }
    }

    /// The session owns the result. Encounters owns the file and the open fight.
    pub fn answer_run_undo(
        &mut self,
        exchange: impl FnOnce(&RunTarget, &mut Option<DeletedRun>) -> Result<(), String>,
    ) -> bool {
        let Some(request) = self.run_undo.take() else {
            return false;
        };
        if self.acts.applied(request.order).is_some() {
            let answer = exchange(&request.target, &mut request.held.borrow_mut());
            self.record_identity_answer(request.order, answer);
        }
        true
    }

    /// Why a run that the plan asked for did not open.
    pub fn fight_not_opened(&mut self, why: String) {
        self.acts.refuse(why);
        self.acts.offer("Open Encounters", |sessions| {
            sessions.asks.push(Ask::Encounters);
        });
    }

    /// The fights or the groups as last listed, for the list of an open Add menu.
    pub fn names_to_add(&self, list: usize) -> Option<(Revision, &ChoiceList<AddFile>)> {
        let names = self.add_names.as_ref()?;
        Some((names.revision, &names.lists[list]))
    }

    /// Row `at` of the list of an open Add menu, with its facts: whether the open plan has it, and
    /// its creatures. A draft of the fight gives the facts, as it does in the plan.
    pub fn name_to_add(
        &self,
        list: usize,
        at: usize,
        draft: impl Fn(Uuid) -> Option<DraftFight>,
    ) -> Option<(ChoiceRow<AddFile>, String)> {
        let names = self.add_names.as_ref()?;
        let row = names.lists[list].get(names.lists[list].key_at(at)?)?;
        let is_it = |row: &Row| match (&row.what, list) {
            (What::Fight(fight, _), 0) => *fight == at,
            (What::Group(group), 1) => *group == at,
            _ => false,
        };
        let rows = self.selected.and_then(|open| self.reads.rows.get(&open));
        let planned = rows.is_some_and(|(_, rows)| rows.list.iter().any(is_it));
        let draft = (list == 0).then(|| draft(row.key.id)).flatten();
        let draft = draft.map(|draft| about_fight("Draft", &draft.difficulty, &draft.summary));
        let about = draft.as_ref().unwrap_or(&names.about[list][at]);
        let parts = [planned.then_some("In the plan"), Some(about.as_str())];
        Some((row, crate::design::joined(parts.into_iter().flatten())))
    }

    pub fn add_names(&mut self, plan: &Plan<'_>) -> &Arc<AddNames> {
        let old = |names: &mut Arc<AddNames>| names.revision != plan.fights_revision;
        self.add_names.take_if(old);
        self.add_names
            .get_or_insert_with(|| Arc::new(AddNames::new(plan)))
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
