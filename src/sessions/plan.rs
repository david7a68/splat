//! The Session page's plan: its rows (planned, open and played fights, groups and events), the
//! Add strip, a row's menu and its opened detail.
#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use super::DiskLook;
use super::{
    Plan, Sessions, kept,
    kept::{Held, PlanKind},
};
use crate::{
    design::{
        self, Tone,
        outcome::{
            Choice, Fault as MessageFault, FaultMessage, KeptLine, KeptOutcome, MessageChoice,
            Messages, Notice, Outcome, PaneFrame, Said, Sentence, Severity, UndoStep, Verb,
        },
    },
    encounter_run::fight_summary,
    encounters::PlanFight,
    lookup::ContentIndex,
    resolved::Resolved,
    sessions::{
        ActFault, Apply, NOT_SAVED, NoteUndo, PlanLine, RewardsFault, TaskLine, add_scene,
        change_line, each_linked_name, insert_in_plan, plain_links, ticked,
    },
    timeline::{
        self, Book, checks,
        page::{PlanNames, added_message, file_act, file_messages},
        removed_event_words,
    },
};
use splat::content::links::{fold, same_name};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use uuid::Uuid;

/// What the plan's results were issued over: the session folder whose results they are, and
/// the note's words and the timeline's events just after the act. The next edit of either ends
/// that folder's results.
pub(super) struct PlanWitness {
    root: std::path::PathBuf,
    body: String,
    events: Vec<timeline::Event>,
}

/// The inputs of the plan's Add words besides its store: the book's revision (the event's rest
/// ruling and the fights in its session) and the saved-run facts' (which of them keep their HP).
pub(super) type AddedInputs = (design::memo::Revision, design::memo::Revision);

/// A plan notice that the DM must check: a deleted run that kept a problem, a rewards fault.
enum PlanFault {
    Check(Sentence),
    /// A fault whose cause gives its own tone (R41: an unreadable run folder is an error).
    Toned(Sentence, Severity),
}

impl MessageFault for PlanFault {
    fn severity(&self) -> Severity {
        match self {
            Self::Check(_) => Severity::NeedsFixing,
            Self::Toned(_, severity) => *severity,
        }
    }
    fn cause(&self) -> Sentence {
        match self {
            Self::Check(words) | Self::Toned(words, _) => words.clone(),
        }
    }
}

/// What the DM chose in the plan's message footer. It is done after the footer is drawn, so
/// the footer's messages borrow nothing that the plan's rows change.
#[derive(Clone, Debug, PartialEq)]
pub enum FooterAct {
    GoToGroup,
    GoToEncounters,
    DismissFight,
    UndoGroupDiscard,
    UndoNoteChange,
    UndoDeletedRun,
    /// `Undo add`: the press's ticket names the result (`Sessions::added`).
    UndoAdd,
    UndoRemove,
    UndoRuling,
    /// `Undo add` or `Undo remove` of a scene: the press's ticket names the result, whose data
    /// says which.
    UndoScene,
    Rewards(RewardsAct),
    UndoPlanLine,
    File(timeline::page::FileAct),
    /// `Undo move` of a moved row (`Sessions::undo_plan_move`).
    UndoMove,
}

fn pressed(act: FooterAct) -> super::SessionAct {
    super::SessionAct::Plan(act)
}

/// Words the plan builds as text from its data (event labels, rewards, a removal), or that come
/// from a file or the system. The one place this file takes them as a sentence.
#[allow(
    clippy::disallowed_methods,
    reason = "words built from the data of the plan, or from a file or the system, as text (design::results::STAGED)"
)]
fn as_sentence(words: &str) -> Sentence {
    Sentence::outside(words).unwrap_or(crate::sentence!("Something changed."))
}
/// A list longer than this gets a search, and it scrolls instead of leaving the window.
pub const FIGHT_SEARCH_FROM: usize = 8;

/// One file an Add menu lists: a fight's or a group's id and its path from the campaign's root.
/// A menu's row is this file, so a pick names the file the DM saw, never only its id (a sync
/// copy keeps the id) or its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AddFile {
    pub id: Uuid,
    pub path: Arc<str>,
}

/// What the Add menus list: the campaign's fights and groups, each list by file with its names'
/// index (`matching::choices::ChoiceList`), so two of one name are two rows. Made once for each
/// read of them (`Plan::fights_revision`), where the plan view's data is made
/// (`Sessions::gv_plan`), never at a menu's open or a keystroke. A menu's search reads only the
/// names its words can be in. What a pick writes is decided at the pick (`plan_link_to`).
pub struct AddNames {
    /// The read of the fights and groups these are.
    revision: design::memo::Revision,
    /// The Fight menu's list, then the Group menu's.
    lists: [splat_content::matching::choices::ChoiceList<AddFile>; 2],
}

impl AddNames {
    pub(super) fn new(plan: &Plan<'_>) -> Self {
        let list = |items: Vec<(Uuid, &str, &str)>| {
            splat_content::matching::choices::ChoiceList::new(items.into_iter().map(
                |(id, name, path)| {
                    (
                        AddFile {
                            id,
                            path: path.into(),
                        },
                        name.to_owned(),
                        Some(path.to_owned()),
                    )
                },
            ))
        };
        let fights = plan
            .fights
            .iter()
            .map(|fight| (fight.id, fight.name.as_str(), fight.path.as_str()))
            .collect();
        let groups = plan
            .groups
            .iter()
            .map(|group| (group.id, group.name.as_str(), group.path.as_str()))
            .collect();
        Self {
            revision: plan.fights_revision,
            lists: [list(fights), list(groups)],
        }
    }

    /// The Group menu's list when `group`, else the Fight menu's.
    pub fn choices(&self, group: bool) -> &splat_content::matching::choices::ChoiceList<AddFile> {
        &self.lists[usize::from(group)]
    }

    /// The read of the fights and groups these are.
    pub fn revision(&self) -> design::memo::Revision {
        self.revision
    }
}

/// Recheck the picked file against the newest index and read back the link before writing it.
pub(super) fn plan_link_to(plan: &Plan<'_>, group: bool, file: &AddFile) -> Result<String, String> {
    let Some(picked) = plan.targets.picked(group, file.id, &file.path) else {
        return Err(format!(
            "{} is no longer in the campaign, or it changed. Look at the list again.",
            file.path
        ));
    };
    let name = plan.targets.file(picked).0;
    let link = splat_session_records::encounters::file_link(&file.path, name)?;
    let read = crate::sessions::each_link(&format!("- {link}"));
    let resolved = match read.as_slice() {
        [(linked, _)] => plan.targets.resolve(linked),
        _ => Resolved::None,
    };
    match resolved {
        Resolved::One(target) if target == picked => Ok(link),
        Resolved::Many(targets) => {
            // Another file of this name, else a copy that keeps this file's id.
            let shared_name = targets
                .iter()
                .any(|&other| other != picked && same_name(plan.targets.file(other).0, name));
            Err(if shared_name {
                format!(
                    "More than one fight or group is named {name}, so the plan cannot link this one. Rename one of them, then add it."
                )
            } else {
                format!(
                    "Another file has the id of {}, so the plan cannot link it. Remove the copy, then add it.",
                    file.path
                )
            })
        }
        Resolved::One(_) | Resolved::None => Err(format!(
            "A link to {name} would not lead to {}, so the plan cannot link it. Rename it without # | [ ] ^, then add it.",
            file.path
        )),
    }
}

/// A planned fight's unfinished run: the one whose save names its encounter, else the one of a
/// save that names none, by the fight's name while one fight has it. Both are looked up once for
/// each change of the runs (`Encounters::plan_fights`), so this searches nothing (issue #1041).
pub(super) fn planned_saved_run(fight: &PlanFight) -> Option<&crate::encounter_run::SavedRunInfo> {
    fight.saved.as_ref().or(fight.unsourced.as_ref())
}

/// A fight's players in the party bar's order, so the two read alike side by side. A player the
/// party no longer has follows, in the fight's order.
fn in_party_order<'a>(
    rows: &'a [crate::encounter_run::FightRow],
    party: &[Uuid],
) -> Vec<&'a crate::encounter_run::FightRow> {
    let mut players: Vec<_> = rows.iter().filter(|row| row.player).collect();
    players.sort_by_key(|row| {
        party
            .iter()
            .position(|id| *id == row.id)
            .unwrap_or(usize::MAX)
    });
    players
}

/// A group can also be linked outside the plan. Only a link inside the plan may be removed.
fn group_link(
    body: &str,
    targets: &Targets,
    group: &Resolved<Target>,
) -> Option<crate::sessions::PlanLink> {
    crate::sessions::plan_links_in(body, &crate::sessions::headings(body))
        .into_iter()
        .find(|link| targets.resolve(&link.name) == *group)
}

#[cfg(test)]
fn unlink_group(body: &mut String, name: &str) {
    let path = format!("Groups/{name}.md");
    let targets = Targets::new(
        std::iter::empty(),
        std::iter::once((name, path.as_str(), Uuid::new_v4())),
    );
    if let Some(link) = group_link(body, &targets, &targets.resolve(name)) {
        *body = unlink(body, &link);
    }
}

/// The note's words without the `occurrence`-th plan link (`plan_links_in`) to `name`; the same
/// words when there is none.
#[cfg(test)]
fn unlink_planned_fight(body: &str, name: &str, occurrence: usize) -> String {
    crate::sessions::plan_links_in(body, &crate::sessions::headings(body))
        .into_iter()
        .filter(|link| same_name(&link.name, name))
        .nth(occurrence)
        .map_or_else(|| body.to_owned(), |link| unlink(body, &link))
}

/// The note's words without the plan link `link` (`PlanLink`), which `body` holds: an isolated
/// plan line goes whole, and a link in a sentence leaves its words.
fn unlink(body: &str, link: &crate::sessions::PlanLink) -> String {
    let line = &body[link.line.clone()];
    let (at, end) = (
        link.link.start - link.line.start,
        link.link.end - link.line.start,
    );
    let target = &line[at + 2..end - 2];
    let prefix = line[..at].trim();
    let mut out = body.to_owned();
    if matches!(
        prefix,
        "" | "-" | "*" | "- [ ]" | "- [x]" | "- [X]" | "* [ ]" | "* [x]"
    ) && checks::marked(&line[end..]).words.trim().is_empty()
    {
        out.replace_range(link.line.clone(), "");
    } else {
        out.replace_range(
            link.link.clone(),
            target.rsplit('|').next().unwrap_or(target),
        );
    }
    out
}

/// A played event's unfinished saved run, unless it is the open run.
pub(super) fn planned_event_run<'a>(
    event: &crate::timeline::Event,
    plan: &Plan<'a>,
    running: bool,
) -> Option<&'a crate::encounter_run::SavedRunInfo> {
    event
        .run
        .filter(|_| !running)
        .and_then(|run| plan.saved_runs.unfinished_with_id(run))
}

/// Why a played fight's summary cannot show: its run folder's cause (R41, in Encounters' words
/// and tone), or another cause in words.
#[derive(Debug)]
pub(crate) enum FightFault {
    Folder(crate::encounter_run::RunFolderFault),
    Other(String),
}

/// The open played fight's summary, with the run's file as last found (or why not), by its run.
pub(crate) type KeptFight = (
    Uuid,
    Option<Result<std::path::PathBuf, crate::encounter_run::FindRunFault>>,
    Result<crate::encounter_run::FightSummary, FightFault>,
    // The summary's log as read: a hash of its entries, taken once at the read, which keys the
    // Log's laid-out view (`log_view`), so a log read again with other words is laid out again.
    LogRevision,
);

/// A hash of a played fight's log, taken when its summary is read from disk.
pub(crate) type LogRevision = u64;

/// The revision of `log`: its entries' words, in order.
fn log_revision(log: &[String]) -> LogRevision {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    log.hash(&mut hasher);
    hasher.finish()
}

/// The removal action a deletion of this run follows: the book's live removal, when its event
/// is that same run's. A deletion in another fight or session replaces no removal.
fn removal_replaced_by(book: &Book, deleted_run: Option<Uuid>) -> Option<u64> {
    book.removed_event()
        .filter(|event| deleted_run.is_some() && event.run == deleted_run)
        .and(book.removal_action())
}

/// A scene of the plan: a task line that links no fight and no group.
pub(super) struct Scene {
    pub(super) task: TaskLine,
    /// The one entry that its words link, when they link exactly one.
    pub(super) entry: Option<SceneEntry>,
    /// Its words link a name and no entry has it (X14): it says `Not found`.
    pub(super) not_found: bool,
    /// Its entry had a second line when it was last found, so `Not found` takes that line; else
    /// it ends the words' own line, so the row keeps its height (review round 1).
    pub(super) second_line: bool,
}

pub(super) struct SceneEntry {
    /// Its kind, status and place, for a World entry.
    pub(super) detail: Option<String>,
    /// The fight that its `Start fight` starts, for an NPC or a creature.
    pub(super) start: Option<crate::world::StartFight>,
    /// The entry's ID, when it is a campaign World entry whose Log takes a line (F6).
    pub(super) log: Option<(Uuid, String)>,
}

/// A World entry's kind, status and place, as a scene's second line and a suggestion say it.
fn world_detail(index: &ContentIndex, at: usize) -> String {
    let item = &index.items[at];
    let kind = if crate::world::world_type(&item.entry) == crate::world::WorldType::NPC {
        "NPC".to_owned()
    } else {
        item.subtitle.clone()
    };
    let place = index
        .place_of(item.entry.id)
        .map(|place| index.items[place].entry.name.clone());
    [
        Some(kind),
        Some(crate::world::status(&item.entry).to_owned()),
        place,
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn is_world(index: &ContentIndex, at: usize) -> bool {
    crate::world::is_world(&index.items[at])
}

use crate::saved_runs::SavedRuns;
pub(super) use splat_session_records::encounters::{PlanNames as Targets, PlanTarget as Target};

#[cfg(test)]
pub(super) fn targets(
    fights: &[PlanFight],
    groups: &[Arc<crate::encounter_run::RunGroup>],
) -> Arc<Targets> {
    Arc::new(Targets::new(
        fights
            .iter()
            .map(|f| (f.name.as_str(), f.path.as_str(), f.id)),
        groups
            .iter()
            .map(|g| (g.name.as_str(), g.path.as_str(), g.id)),
    ))
}

impl crate::sessions::PlanEntry {
    pub(super) fn is_fight_line(&self, targets: &Targets) -> bool {
        self.form().is_fight_line(|word| targets.knows(word))
    }

    fn fights(
        self,
        targets: &Targets,
    ) -> impl Iterator<Item = (crate::sessions::PlanLink, Resolved<Target>)> {
        self.links.into_iter().filter_map(|link| {
            let found = targets.resolve(&link.name);
            let has_fight = match &found {
                Resolved::One(target) => matches!(target, Target::Fight(_)),
                Resolved::Many(items) => items
                    .iter()
                    .any(|target| matches!(target, Target::Fight(_))),
                Resolved::None => false,
            };
            has_fight.then_some((link, found))
        })
    }
}

/// The one entry that a scene's words link, when they link exactly one.
fn scene_entry(index: &ContentIndex, words: &str) -> Option<SceneEntry> {
    let mut found = Vec::new();
    for name in each_linked_name(words) {
        if let crate::world::Go::Item(at, _) = index.resolve_link(&name, None)
            && !found.contains(&at)
        {
            found.push(at);
        }
    }
    let [at] = found[..] else {
        return None;
    };
    let item = &index.items[at];
    Some(SceneEntry {
        detail: is_world(index, at).then(|| world_detail(index, at)),
        start: crate::world::start_fight(item, index),
        log: crate::world::takes_log(item, index).then(|| (item.entry.id, item.entry.name.clone())),
    })
}

/// Whether a scene's words link a name and every one of them is missing from the campaign: its
/// entry is gone. A name that two entries share is not gone. With the content not yet read,
/// this is not known, and the caller says nothing.
fn links_no_entry(index: &ContentIndex, words: &str) -> bool {
    let names = each_linked_name(words);
    !names.is_empty()
        && names
            .iter()
            .all(|name| matches!(index.resolve_link(name, None), crate::world::Go::Missing(_)))
}

/// A scene's words that are outside its links, as `Add to Log` starts its field with them:
/// `[[Captain Varra]]: the ropes` gives `the ropes`.
pub(super) fn words_outside_links(words: &str) -> String {
    let out = splat_content::content::uses::map_link_words(words, |_| "");
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | ';' | ',' | '-' | '–' | '—'))
        .to_owned()
}

/// One line of the plan as the plan draws it.
enum ModelLine {
    Scene(Scene),
    /// Original targets and byte ranges, one per occurrence, in note order.
    Fights(Vec<(crate::sessions::PlanLink, Resolved<Target>)>),
}

/// The note's plan as rows: which lines are scenes, with what each scene links, and which
/// fights each other line plans. The one owner of that rule; Read uses it too.
pub(super) struct PlanModel {
    lines: Vec<ModelLine>,
}

impl PlanModel {
    /// The scene on model line `line` (a line a projection listed as a scene).
    pub(super) fn scene(&self, line: usize) -> &Scene {
        self.scene_at(line)
            .expect("a projection lists only scene lines as scenes")
    }

    pub(super) fn scene_at(&self, line: usize) -> Option<&Scene> {
        match self.lines.get(line)? {
            ModelLine::Scene(scene) => Some(scene),
            ModelLine::Fights(_) => None,
        }
    }

    #[cfg(test)]
    /// The work that the cache keeps off quiet frames: the note's plan read line by line, and
    /// each scene's link resolved.
    pub(super) fn build(
        body: &str,
        fights: &[PlanFight],
        groups: &[Arc<crate::encounter_run::RunGroup>],
        index: Option<&ContentIndex>,
    ) -> Self {
        Self::build_in(
            body,
            &crate::sessions::headings(body),
            &targets(fights, groups),
            index,
        )
    }

    /// The same, with the headings of `body` read before (`crate::sessions::headings`).
    pub(super) fn build_in(
        body: &str,
        headings: &crate::sessions::Headings,
        targets: &Targets,
        index: Option<&ContentIndex>,
    ) -> Self {
        let lines = crate::sessions::plan_entries_in(body, headings)
            .into_iter()
            .map(|entry| {
                if !entry.is_fight_line(targets)
                    && let PlanLine::Task(task) = entry.line
                {
                    let entry = index.and_then(|index| scene_entry(index, &task.words));
                    let not_found = index.is_some_and(|index| links_no_entry(index, &task.words));
                    ModelLine::Scene(Scene {
                        task,
                        entry,
                        not_found,
                        second_line: false,
                    })
                } else {
                    ModelLine::Fights(entry.fights(targets).collect())
                }
            })
            .collect();
        Self { lines }
    }

    /// What each linked name's entry looked like when it was found: whether it had a second
    /// line. A scene whose entry is gone keeps the row it had: `Not found` on that second line,
    /// else at the end of its words' line. `seen` is the plan's, kept from one build to the next.
    /// Mark each scene whose entry's Log already holds a line of this session (the note at
    /// `note`): its row says `Logged` once `Add to Log` acted. Read from the campaign's index, so
    /// a Log line written by hand counts too, and one removed stops counting.
    /// Each scene's entry whose Log holds a line that links this session's note: its facts
    /// say so (`LOGGED`).
    fn mark_logged(&mut self, index: Option<&ContentIndex>, note: Option<&std::path::Path>) {
        let (Some(index), Some(note)) = (index, note) else {
            return;
        };
        let logged: std::collections::HashSet<Uuid> = index
            .world_changes(note)
            .into_iter()
            .map(|(source, _)| index.items[source].entry.id)
            .collect();
        for line in &mut self.lines {
            if let ModelLine::Scene(Scene {
                entry: Some(entry), ..
            }) = line
            {
                // A fact of the entry, not of one scene: a Log line does not say which scene
                // it came from, so every row of the entry says it, and Add to Log stays.
                if entry
                    .log
                    .as_ref()
                    .is_some_and(|(id, _)| logged.contains(id))
                {
                    entry.detail = Some(match entry.detail.take() {
                        Some(facts) if !facts.trim().is_empty() => format!("{facts} · {LOGGED}"),
                        _ => LOGGED.to_owned(),
                    });
                }
            }
        }
    }

    fn place_not_found(&mut self, seen: &mut std::collections::HashMap<String, bool>) {
        for line in &mut self.lines {
            let ModelLine::Scene(scene) = line else {
                continue;
            };
            let names = each_linked_name(&scene.task.words);
            if let Some(entry) = &scene.entry {
                for name in &names {
                    seen.insert(fold(name), entry.detail.is_some());
                }
            }
            scene.second_line = scene.not_found
                && names
                    .iter()
                    .any(|name| seen.get(&fold(name)) == Some(&true));
        }
    }

    /// Each scene's whole line, as the note holds it.
    pub(super) fn scene_lines(&self) -> Vec<&str> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                ModelLine::Scene(scene) => Some(scene.task.line.as_str()),
                ModelLine::Fights(_) => None,
            })
            .collect()
    }
}

/// The plan model, built again only when what it reads changes: the session, the note's words
/// (its draft's revision), the campaign's content (the index's generation), or the names of the
/// campaign's encounters and groups.
#[derive(Default)]
pub(super) struct PlanModelCache {
    key: Option<(Option<Uuid>, u64, Option<u64>, design::memo::Revision)>,
    model: Option<Arc<PlanModel>>,
    /// How often a frame asked for the model, and how often it was built.
    pub(super) reached: usize,
    pub(super) builds: usize,
    /// Per linked name, whether its entry had a second line when last found
    /// (`PlanModel::place_not_found`).
    seen: std::collections::HashMap<String, bool>,
}

/// What a plan projection is worked out from: revisions and ids only, so a quiet frame compares
/// a few words and hashes no name (layout 11c A2a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProjectionInputs {
    session: Option<Uuid>,
    draft: u64,
    book: design::memo::Revision,
    /// The campaign's fights and groups: both come from the Encounters snapshot, whose revision
    /// `Plan::fights_revision` is.
    fights: design::memo::Revision,
    index: Option<u64>,
    runs: design::memo::Revision,
}

/// The plan's projection, kept by its inputs' revision.
#[derive(Default)]
pub(super) struct ProjectionCache {
    inputs: Option<design::memo::Revised<ProjectionInputs>>,
    kept: design::memo::Memo<design::memo::Revision, Arc<PlanProjection>>,
    /// How often a frame asked for the projection, and how often one was built (the
    /// quiet-frame proof counts both).
    pub(super) reached: usize,
    pub(super) builds: usize,
}

impl ProjectionCache {
    /// The projection of `note`'s plan, with its model from `models`: built again only when
    /// what it reads changes (`ProjectionInputs`). Each cache keeps one note's: the selected
    /// session's, or the played session's while another is selected (`PlayedPlan`).
    pub(super) fn project(
        &mut self,
        models: &mut PlanModelCache,
        note: &NoteWords<'_>,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&ContentIndex>,
    ) -> Arc<PlanProjection> {
        let model = models.model(note, index, plan);
        let inputs = ProjectionInputs {
            session: note.session,
            draft: note.revision,
            book: book.revision(),
            fights: plan.fights_revision,
            runs: plan.saved_runs_revision,
            index: index.map(ContentIndex::generation),
        };
        self.reached += 1;
        let revision = match &mut self.inputs {
            Some(kept) => {
                kept.set(inputs);
                kept.revision()
            }
            None => self
                .inputs
                .insert(design::memo::Revised::new(inputs))
                .revision(),
        };
        let builds = &mut self.builds;
        Arc::clone(self.kept.get_or(revision, || {
            *builds += 1;
            // The draft's headings, read once for its words (`NoteBody::headings`); a played
            // note's, read here, once per read.
            let headings = note.words.map_or_else(
                || Arc::new(crate::sessions::headings(note.text)),
                |words| words.headings(),
            );
            // The Timeline events the words link, read once for them: the draft's
            // (`NoteBody::mentions`), or the played note's, with its read (`PlayedRead::Note`).
            let mentions = note.words.map_or(note.mentions, |words| words.mentions());
            Arc::new(PlanProjection::build(
                revision,
                model,
                (note.as_str(), &headings, mentions),
                book,
                note.session,
                plan,
            ))
        }))
    }
}

/// The selected session's note, as its draft holds it (`session` names it in the projection's
/// inputs).
fn selected_words(draft: Option<&crate::sessions::Draft>, session: Option<Uuid>) -> NoteWords<'_> {
    NoteWords {
        session,
        path: draft.map(|draft| draft.path.as_path()),
        words: draft.map(|draft| &draft.body),
        text: "",
        mentions: &[],
        revision: draft.map_or(0, crate::sessions::Draft::revision),
    }
}

/// A session note's words that a plan is worked out from, with their revision: the selected
/// session's draft (`words`), or the played session's file while another session is selected
/// (`text`, from `PlayedPlan`).
pub(super) struct NoteWords<'a> {
    pub(super) session: Option<Uuid>,
    /// The note's file, which a World entry's Log line links.
    pub(super) path: Option<&'a std::path::Path>,
    pub(super) words: Option<&'a splat_content_ui::note_draft::NoteBody>,
    pub(super) text: &'a str,
    /// The ids of the events `text` links, read with it (`PlayedRead::Note`).
    pub(super) mentions: &'a [String],
    pub(super) revision: u64,
}

impl NoteWords<'_> {
    pub(super) fn as_str(&self) -> &str {
        self.words.map_or(self.text, |words| words.as_str())
    }
}

/// The plan of the session being played while another session is selected on Sessions (the
/// DM screen's encounter tile, `Sessions::gv_coming`): the selection, its draft, its results
/// and its Undo stay as they are. One owner holds the checked read of the note's file AND the
/// model and the projection made from it, so none of them outlives the read it came from: when
/// this goes, all go. Its owner is `Sessions` (`played`); it ends at a change of the played
/// session or of the notes list, and at each select (the draft that was open may have saved the
/// note). A change of the file is read at the page's disk check (`follow_disk`), as an open
/// note's is. Each read takes a revision from `Sessions::played_reads`, which never repeats, so
/// no cache can take a new read for an old one.
pub(super) struct PlayedPlan {
    session: Uuid,
    /// The notes list's revision when the note's files were found.
    notes: design::memo::Revision,
    /// The note's file, and each other file that claims the session; and the campaign's
    /// folder, which the words name them from.
    path: std::path::PathBuf,
    also: Vec<std::path::PathBuf>,
    root: Option<std::path::PathBuf>,
    read: PlayedRead,
    revision: u64,
    model: PlanModelCache,
    projection: ProjectionCache,
}

/// What one read of the played session's note found.
pub(super) enum PlayedRead {
    /// The note, with `\n` line endings, where its words start after the properties, and the
    /// ids of the events its words link (`timeline::referenced_ids`, once per read).
    Note {
        text: String,
        body: usize,
        mentions: Vec<String>,
        snapshot: Option<splat_content_ui::note_editor::history::Snapshot>,
    },
    /// The file cannot be read, or it is not this session's note now.
    Unreadable(PlayedFault),
    /// Two files claim the session (a sync conflict's copy): each file, as the campaign names
    /// it.
    TwoFiles(Vec<String>),
}

/// Why the played session's plan cannot be read: the tile names it and offers no act.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayedFault {
    /// The file could not be read: the file, and the system's words.
    File { file: String, reason: String },
    /// The file reads, but its properties are not this session's note.
    Properties { file: String },
    /// Two files claim the session: each file.
    TwoFiles(Vec<String>),
}

impl PlayedFault {
    /// The words the tile shows in place of the plan.
    pub fn words(&self) -> String {
        match self {
            Self::File { file, reason } => {
                format!("Splat cannot read this session’s note, {file}: {reason}")
            }
            Self::Properties { file } => {
                format!("Splat cannot read the properties of this session’s note, {file}.")
            }
            Self::TwoFiles(files) => {
                format!(
                    "Two files claim this session’s note: {}.",
                    files.join(" and ")
                )
            }
        }
    }
}

impl PlayedPlan {
    /// `session`'s note at `path` (with the other files that claim it, in the campaign's folder
    /// `root`), read now with a new `revision`.
    pub(super) fn read(
        session: Uuid,
        notes: design::memo::Revision,
        (path, also, root): (
            &std::path::Path,
            &[std::path::PathBuf],
            Option<std::path::PathBuf>,
        ),
        revision: u64,
    ) -> Self {
        Self {
            session,
            notes,
            read: Self::look(session, path, also, root.as_deref()),
            path: path.to_path_buf(),
            also: also.to_vec(),
            root,
            revision,
            model: PlanModelCache::default(),
            projection: ProjectionCache::default(),
        }
    }

    /// One read of the note's file: the note, a fault, or the files that claim it.
    fn look(
        session: Uuid,
        path: &std::path::Path,
        also: &[std::path::PathBuf],
        root: Option<&std::path::Path>,
    ) -> PlayedRead {
        // A file as the campaign names it: its path in the campaign's folder.
        let shown = |path: &std::path::Path| {
            root.and_then(|root| path.strip_prefix(root).ok())
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned()
        };
        if !also.is_empty() {
            return PlayedRead::TwoFiles(
                std::iter::once(path)
                    .chain(also.iter().map(std::path::PathBuf::as_path))
                    .map(shown)
                    .collect(),
            );
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => splat_content_ui::note_editor::normalise_line_endings(&text).into_owned(),
            Err(error) => {
                return PlayedRead::Unreadable(PlayedFault::File {
                    file: shown(path),
                    reason: splat_content::file_fault::cause(&error),
                });
            }
        };
        if splat_content_ui::session_notes::parse_note(path, &text)
            .is_none_or(|note| note.id != session)
        {
            return PlayedRead::Unreadable(PlayedFault::Properties { file: shown(path) });
        }
        let body = text.len() - crate::sessions::body_of(&text).len();
        let mentions = crate::timeline::referenced_ids(&text[body..]);
        PlayedRead::Note {
            text,
            body,
            mentions,
            snapshot: None,
        }
    }

    /// This read's revision, which no other read of any note has.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether this is `session`'s note as the notes list at `notes` finds it.
    pub(super) fn is(&self, session: Uuid, notes: design::memo::Revision) -> bool {
        self.session == session && self.notes == notes
    }

    /// The file is read again. A read that finds anything else (other words, a fault, the words
    /// again after a fault) is a new read with a new `revision` from `reads`, and the caches
    /// made from the last read go: no old words stay on screen as if they were current.
    pub(super) fn follow_disk(&mut self, reads: &mut u64) {
        let read = Self::look(self.session, &self.path, &self.also, self.root.as_deref());
        let same = match (&read, &self.read) {
            (PlayedRead::Note { text, .. }, PlayedRead::Note { text: kept, .. }) => text == kept,
            (PlayedRead::Unreadable(fault), PlayedRead::Unreadable(kept)) => fault == kept,
            (PlayedRead::TwoFiles(files), PlayedRead::TwoFiles(kept)) => files == kept,
            _ => false,
        };
        if !same {
            *reads += 1;
            self.read = read;
            self.revision = *reads;
            self.model = PlanModelCache::default();
            self.projection = ProjectionCache::default();
        }
    }

    /// The note's words after its properties, or why the plan cannot be read.
    pub(super) fn body(&self) -> Result<&str, PlayedFault> {
        match &self.read {
            PlayedRead::Note { text, body, .. } => Ok(&text[*body..]),
            PlayedRead::Unreadable(fault) => Err(fault.clone()),
            PlayedRead::TwoFiles(files) => Err(PlayedFault::TwoFiles(files.clone())),
        }
    }

    /// A read-only scene or heading menu uses the same checked file as the
    /// plan, including its lifetime. A new file read has a new revision.
    pub(super) fn snapshot(&mut self) -> Option<splat_content_ui::note_editor::history::Snapshot> {
        let PlayedRead::Note {
            text,
            body,
            snapshot,
            ..
        } = &mut self.read
        else {
            return None;
        };
        Some(
            snapshot
                .get_or_insert_with(|| {
                    splat_content_ui::note_editor::history::Versions::new().snapshot(&text[*body..])
                })
                .clone(),
        )
    }

    /// The plan's projection of this read, and its revision, from this read's own caches; or
    /// why the plan cannot be read.
    pub(super) fn project(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&ContentIndex>,
    ) -> Result<Arc<PlanProjection>, PlayedFault> {
        let PlayedRead::Note {
            text,
            body,
            mentions,
            ..
        } = &self.read
        else {
            return Err(self.body().expect_err("a read with no note is a fault"));
        };
        let words = NoteWords {
            session: Some(self.session),
            path: Some(&self.path),
            words: None,
            text: &text[*body..],
            mentions,
            revision: self.revision,
        };
        Ok(self
            .projection
            .project(&mut self.model, &words, book, plan, index))
    }
}

/// The words a scene's entry facts end with once its Log holds a line of this session.
pub(super) const LOGGED: &str = "Logged this session";

impl PlanModelCache {
    /// The plan model of `note`, built again only when what it reads changes: the session,
    /// the note's words (their revision), the campaign's content (the index's generation), or
    /// the names of the campaign's encounters and groups.
    pub(super) fn model(
        &mut self,
        note: &NoteWords<'_>,
        index: Option<&ContentIndex>,
        plan: &Plan<'_>,
    ) -> Arc<PlanModel> {
        // The fights' and groups' names come from the Encounters snapshot: its revision
        // (`Plan::fights_revision`) keys them, so a quiet frame hashes no name (layout 11c A2a).
        let key = (
            note.session,
            note.revision,
            index.map(ContentIndex::generation),
            plan.fights_revision,
        );
        self.reached += 1;
        if self.key != Some(key) || self.model.is_none() {
            self.builds += 1;
            let mut model = match note.words {
                // The draft's headings, read once for its words (`NoteBody::headings`).
                Some(words) => {
                    PlanModel::build_in(words.as_str(), &words.headings(), &plan.targets, index)
                }
                None => PlanModel::build_in(
                    note.text,
                    &crate::sessions::headings(note.text),
                    &plan.targets,
                    index,
                ),
            };
            model.place_not_found(&mut self.seen);
            model.mark_logged(index, note.path);
            self.model = Some(Arc::new(model));
            self.key = Some(key);
        }
        Arc::clone(self.model.as_ref().expect("the model was just built"))
    }
}

/// A visible item in the note's order. A scene's slot remains stable when
/// the DM adds a group between it and the next fight.
#[derive(Clone, Copy)]
pub(super) enum PlanItem {
    Scene { line: usize, slot: (usize, usize) },
    Fight(usize),
    Group(usize),
}

/// What the plan's closed rows read from their data (layout 11c A2a, the v2 review's item 5),
/// worked out once per change of the note, the Timeline, the fights and groups, the saved runs,
/// the content index or the session: the scenes and fights at their places, the groups the note
/// links, the heading's count, the Timeline's days, which events the note links, and each planned
/// fight's removal facts. A quiet frame reads it and copies nothing.
pub(super) struct PlanProjection {
    pub(super) revision: design::memo::Revision,
    pub(super) model: Arc<PlanModel>,
    /// The planned fights still to come: each link and the file it selects in
    /// `Plan::fights` (or a group of the same name), resolved once here (`Targets::resolve`).
    pub(super) planned: Vec<Planned>,
    pub(super) items: Vec<PlanItem>,
    pub(super) scene_count: usize,
    /// The groups the note links that are not fights: each linked name and what it names in
    /// `Plan::groups`, resolved once here (`Targets::resolve`).
    pub(super) planned_groups: Vec<Planned>,
    /// The Timeline's events in this session.
    pub(super) events_here: usize,
    /// The ids of the events the note links (`timeline::referenced_ids`, read once per change of
    /// the words: `NoteBody::mentions`).
    pub(super) linked: std::collections::HashSet<String>,
    pub(super) days: Vec<u32>,
    /// Each planned fight's name, and whether its saved run ended.
    pub(super) planned_results: Vec<(String, bool)>,
    /// The played fight of this session that may continue, by its place in `Book::events`:
    /// the one the rule of Continue fight lets go on (`timeline::can_continue`, which
    /// `encounter_run::continue_blocked` words: the fight played last).
    pub(super) continues: Option<usize>,
    /// The line numbers of the plan items that can move (`plan_order::bounded_items`).
    pub(super) movable: std::collections::HashSet<usize>,
}

/// A plan line's linked name, and what it names now: the plan's rows and the DM screen's
/// encounter tile read this one value, so both name the same files and act on the same one.
pub(super) struct Planned {
    pub(super) name: String,
    pub(super) found: Resolved<Target>,
    /// The item's link inside the plan. A group mentioned only in the rest
    /// of the note has no plan line to move or remove.
    pub(super) link: Option<crate::sessions::PlanLink>,
    /// The number of its link's line in the note's words (`TaskLine::at`'s numbers), made with
    /// the projection: where a move of the row finds its line (`plan_order`).
    pub(super) at: Option<usize>,
    /// The day a planned fight is played on when its line came from a journey's check
    /// (`road_day`).
    pub(super) day: Option<String>,
}

impl PlanProjection {
    fn build(
        revision: design::memo::Revision,
        model: Arc<PlanModel>,
        (body, headings, mentions): (&str, &crate::sessions::Headings, &[String]),
        book: &Book,
        session: Option<Uuid>,
        plan: &Plan<'_>,
    ) -> Self {
        let targets = &plan.targets;
        let mut played = played_in(book.events(), session, targets, plan.saved_runs, false);
        let starts = timeline::clock(book.events());
        let mut planned = Vec::new();
        let line_starts: Vec<_> = std::iter::once(0)
            .chain(body.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let line_number =
            |link: &crate::sessions::PlanLink| line_starts.binary_search(&link.line.start).ok();
        let mut items = Vec::new();
        let mut scene_count = 0;
        let mut within = 0;
        for (at, line) in model.lines.iter().enumerate() {
            match line {
                ModelLine::Scene(scene) => {
                    items.push((
                        Some(scene.task.at),
                        PlanItem::Scene {
                            line: at,
                            slot: (planned.len(), within),
                        },
                    ));
                    within += 1;
                    scene_count += 1;
                }
                ModelLine::Fights(links) => {
                    for (link, found) in links {
                        if take_played(&mut played, targets, found) {
                            let line = line_number(link);
                            items.push((line, PlanItem::Fight(planned.len())));
                            within = 0;
                            planned.push(Planned {
                                name: found.one().map_or_else(
                                    || link.name.clone(),
                                    |t| targets.file(*t).0.to_owned(),
                                ),
                                found: found.clone(),
                                day: road_day(link, book.events(), &starts, session),
                                at: line,
                                link: Some(link.clone()),
                            });
                        }
                    }
                }
            }
        }
        // A link in prose still shows the group. Only its first matching
        // plan link can supply an item, in agreement with group_link.
        let mut group_lines = std::collections::HashMap::new();
        for link in crate::sessions::plan_links_in(body, headings) {
            if let Resolved::One(Target::Group(at)) = targets.resolve(&link.name) {
                group_lines.entry(at).or_insert(link);
            }
        }
        // The note's links outside code blocks (`linked_names_in`): a fenced example plans
        // no group.
        let mut seen = std::collections::HashSet::new();
        let planned_groups: Vec<_> = crate::sessions::linked_names_in(body, headings)
            .into_iter()
            .filter(|name| !targets.has_fight(name))
            .filter_map(|name| {
                let found = targets.resolve(&name);
                match &found {
                    Resolved::None => return None,
                    Resolved::One(target) if !seen.insert(*target) => return None,
                    _ => {}
                }
                let link = match &found {
                    Resolved::One(Target::Group(at)) => group_lines.remove(at),
                    _ => None,
                };
                Some(Planned {
                    name,
                    found,
                    at: link.as_ref().and_then(line_number),
                    link,
                    day: None,
                })
            })
            .collect();
        items.extend(
            planned_groups
                .iter()
                .enumerate()
                .map(|(index, group)| (group.at, PlanItem::Group(index))),
        );
        items.sort_by_key(|(at, _)| at.unwrap_or(usize::MAX));
        let planned_results = planned
            .iter()
            .filter_map(|planned| match planned.found.one() {
                Some(&Target::Fight(at)) => Some(at),
                Some(Target::Group(_)) | None => None,
            })
            .map(|at| {
                let fight = &plan.fights[at];
                (
                    fight.name.clone(),
                    planned_saved_run(fight).is_some_and(|saved| {
                        saved.standing == crate::encounter_run::Standing::Ended
                    }),
                )
            })
            .collect();
        // The rule of Continue fight, once per change: the fight played last, while it is of
        // this session.
        let last = book
            .unreadable()
            .is_none()
            .then(|| timeline::last_play(book.events()))
            .flatten();
        let continues = last.and_then(|last| {
            book.events()
                .iter()
                .position(|event| event.is_in(session) && event.run == Some(last))
        });
        // The plan items that can move: each one Splat can bound in the words (`item_span`).
        let movable =
            super::plan_order::bounded_items(body, items.iter().filter_map(|(at, _)| *at));
        Self {
            revision,
            movable,
            continues,
            scene_count,
            items: items.into_iter().map(|(_, item)| item).collect(),
            events_here: book
                .events()
                .iter()
                .filter(|event| event.is_in(session))
                .count(),
            // The words' own links, read once per change of the words: no search per event.
            linked: mentions.iter().cloned().collect(),
            days: timeline::day_numbers(book.events()),
            model,
            planned,
            planned_groups,
            planned_results,
        }
    }
}

/// Where a scene act's words show: in the plan's message footer (no view draws them among the
/// rows or under the Scene field).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Footer,
}

/// Where each scene result shows in this frame, decided once before anything is drawn. The GPUI
/// plan draws no message among its rows or under the Scene field, so each is `Footer`
/// (`gv_plan_footer`).
#[derive(Clone, Copy, Default)]
pub(super) struct Shown {
    pub(super) added: Option<Place>,
    pub(super) removed: Option<Place>,
    pub(super) fault: Option<Place>,
}

/// What a scene act could not do, while the note's words are the words it met.
#[derive(Debug)]
pub(super) struct Fault {
    pub(super) what: SceneFault,
    pub(super) met: String,
    /// The act waits in the draft: its words end when the note is saved.
    pub(super) waits: bool,
}

/// What a scene act could not do.
#[derive(Debug)]
pub(super) enum SceneFault {
    /// It was refused and wrote nothing: what was not done to which scene, why, and the next
    /// step (ruling M7).
    Refused(design::results::Refusal),
    /// It is in the draft, and the note could not be saved: it waits for the next save.
    NotSaved,
}

impl MessageFault for SceneFault {
    fn severity(&self) -> Severity {
        match self {
            Self::Refused(refusal) => kept::RefusalFault(refusal).severity(),
            Self::NotSaved => Severity::NotSaved,
        }
    }
    fn cause(&self) -> Sentence {
        match self {
            Self::Refused(refusal) => refusal.words(),
            Self::NotSaved => crate::sentence!("Notes not saved."),
        }
    }
}

/// Only the height of the closed rows controls the automatic fold. Opening an
/// event or a Log leaves the scenes in place.
#[derive(Default)]
struct Fold {
    viewport: Option<f32>,
    closed: f32,
    scenes: f32,
    /// The DM opened or closed the scenes in this session.
    open: Option<bool>,
    overflow: bool,
}

impl Fold {
    fn measured(&self) -> bool {
        self.viewport
            .is_some_and(|viewport| self.closed + self.scenes > viewport + 0.5)
    }

    /// Whether the scenes fold now, and whether the heading offers `N scenes`. While `hold`, the
    /// fold stays as it was, so a scene that the DM just added stays where the DM sees it.
    fn state(&mut self, count: usize, hold: bool) -> (bool, bool) {
        if !hold {
            self.overflow = self.measured();
        }
        if count == 0 {
            return (false, false);
        }
        let folded = self.open.map_or(self.overflow, |open| !open);
        (folded, self.overflow || self.open.is_some())
    }
}

/// The open field owns its words until it closes. Escape, selecting another
/// note and deleting a session all take the same path through `park`. Resetting
/// the plan's view state cannot clear a draft.
#[derive(Default)]
pub(super) struct SceneDrafts {
    open: Option<(design::memo::Revised<Uuid>, design::AddField)>,
    parked: BTreeMap<Uuid, String>,
}

/// One opening of the Scene field. Parking or submitting retires its callbacks,
/// even when the same session immediately opens another field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneInput {
    pub session: Uuid,
    opening: design::memo::Revision,
}

/// A draft travels with its owner through the Trash, even across other selections.
pub(super) struct DeletedScene(Uuid, String);

pub(super) type SceneBackup<'a> = (Option<(Uuid, &'a str)>, &'a BTreeMap<Uuid, String>);

impl SceneDrafts {
    pub(super) fn field(&self, selected: Option<Uuid>) -> Option<(SceneInput, &str)> {
        let (owner, field) = self.open.as_ref()?;
        (Some(**owner) == selected).then_some((
            SceneInput {
                session: **owner,
                opening: owner.revision(),
            },
            &field.words,
        ))
    }

    pub(super) fn line(&self) -> Option<(Uuid, &str)> {
        let (id, field) = self.open.as_ref()?;
        (!field.words.is_empty()).then_some((**id, &field.words))
    }

    pub(super) fn set_words(&mut self, words: String) {
        if let Some((_, field)) = &mut self.open {
            field.words = words;
        }
    }

    pub(super) fn park(&mut self) {
        if let Some((id, field)) = self.open.take()
            && !field.words.is_empty()
        {
            self.parked.insert(*id, field.words);
        }
    }

    pub(super) fn select(&mut self, session: Option<Uuid>) {
        self.park();
        if let Some(id) = session
            && let Some(words) = self.parked.remove(&id)
        {
            let mut field = design::AddField::default();
            field.words = words;
            self.open = Some((design::memo::Revised::new(id), field));
        }
    }

    pub(super) fn open(&mut self, id: Uuid) {
        self.select(Some(id));
        let (_, field) = self
            .open
            .get_or_insert_with(|| (design::memo::Revised::new(id), design::AddField::default()));
        field.focus = true;
    }

    /// Save again creates a separate note if the original merely moved.
    /// Otherwise both open and parked drafts follow the replacement.
    pub(super) fn recreated(&mut self, missing: Option<Uuid>, id: Uuid) {
        let Some(previous) = missing else {
            self.park();
            return;
        };
        if let Some((owner, _)) = &mut self.open {
            owner.set(id);
        } else if let Some(words) = self.parked.remove(&previous) {
            self.parked.insert(id, words);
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

    pub(super) fn delete(&mut self, id: Uuid, all_removed: bool) -> Option<DeletedScene> {
        self.park();
        // A copy that survived a partial delete still owns its draft.
        if !all_removed {
            return None;
        }
        self.parked.remove(&id).map(|words| DeletedScene(id, words))
    }

    pub(super) fn undo(&mut self, DeletedScene(id, words): DeletedScene) {
        // The first file may have returned on an earlier attempt. Keep newer work.
        if let Some((owner, field)) = &mut self.open
            && **owner == id
        {
            if field.words.is_empty() {
                field.words = words;
            }
            return;
        }
        self.parked.entry(id).or_insert(words);
    }
}

/// What the plan's scenes keep between frames. Each result belongs to its act and ends as that
/// act's Undo does: at any other change of the note's words, or in another note.
#[derive(Default)]
pub(super) struct Scenes {
    /// A refusal to open a run, until the next attempt, dismissal or a session change.
    pub(super) refused_fight: Option<String>,
    /// After an Add, show the last item of this revision of the note.
    pub(super) reveal_added: Option<u64>,
    pub(super) fault: Option<Fault>,
    /// Why the Scene field's last link was not made; it ends at the field's next words, Cancel,
    /// or a new field.
    pub(super) link_error: Option<String>,
    fold: Fold,
    /// The Scene field had focus on the last frame.
    pub(super) typing: bool,
    /// The Scene field takes the keyboard on its next draw (it opened, or a new session's prep
    /// starts there). The view takes it once.
    pub(super) focus_now: bool,
}

impl Scenes {
    /// A fault ends at another change of the note's words or in another note, or when the words
    /// it waits on are saved. (The scene acts' Undos are the plan's results:
    /// `Sessions::end_scene_marks`.)
    pub(super) fn end_what_changed(&mut self, draft: Option<&crate::sessions::Draft>) {
        if self.fault.as_ref().is_some_and(|fault| {
            draft.is_none_or(|draft| {
                !draft.body.same_words(&fault.met) || (fault.waits && !draft.unsaved())
            })
        }) {
            self.fault = None;
        }
    }
}

/// The scene a refused act names, by its words.
fn scene_thing(words: &str) -> design::results::Thing {
    design::results::Thing::new(
        design::results::Kind::Scene,
        design::results::Name::new(words).unwrap_or(design::results::Name::fallback(
            design::results::Fallback::ThisScene,
        )),
    )
}

/// What a scene act (`undo`: its Undo) that ended in `fault` could not do, against the words it
/// met. A write that is in the draft and waits for its save (an act's, or the note's own write:
/// a tick) says so until a save writes it; never that it was not made.
fn scene_fault(
    draft: &crate::sessions::Draft,
    fault: ActFault,
    (failed, undo): (design::results::FailedAct, bool),
) -> Fault {
    let what = if matches!(fault, ActFault::NotSaved(..) | ActFault::KeptInDraft(_)) {
        SceneFault::NotSaved
    } else {
        let (cause, step) = kept::note_cause(&fault, undo);
        SceneFault::Refused(design::results::Refusal::new(
            failed,
            cause,
            design::results::Recovery::First(step),
        ))
    };
    Fault {
        met: draft.body.as_str().to_owned(),
        waits: matches!(what, SceneFault::NotSaved),
        what,
    }
}

/// A scene act that the plan takes after it draws.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneAct {
    Add(String),
    Reminder(String),
    Tick(TaskLine),
    Remove(TaskLine),
    StartFight(crate::world::StartFight),
    /// A done scene's `Add to Log`: its entry, its name, and the scene's words outside its link.
    AddToLog(Uuid, String, String),
}

/// The day a planned fight's line is played on when the line came from a journey's check:
/// `Day 2 · Road to the ford` (W5-D1). `starts` is `timeline::clock(events)`.
fn road_day(
    link: &crate::sessions::PlanLink,
    events: &[timeline::Event],
    starts: &[Option<u64>],
    session: Option<Uuid>,
) -> Option<String> {
    checks::marked(&link.words)
        .mark
        .and_then(|mark| mark.day_words(events, starts, session))
}

/// A play consumes the first occurrence of its encounter. Only a run with no source
/// can fall back to its title, and only if the title identifies a single fight.
pub(super) fn played_in(
    events: &[timeline::Event],
    session: Option<Uuid>,
    targets: &Targets,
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
        let source = files.next().and_then(|file| file.source);
        if files.any(|file| file.source != source) {
            continue;
        }
        if let Some(id) = targets.run_id(source, &event.title) {
            *played.entry(id).or_default() += 1;
        }
    }
    played
}

pub(super) fn take_played(
    played: &mut BTreeMap<Uuid, usize>,
    targets: &Targets,
    found: &Resolved<Target>,
) -> bool {
    let Some(done) = targets
        .occurrence_id(found)
        .and_then(|id| played.get_mut(&id))
    else {
        return true;
    };
    let waiting = *done == 0;
    *done = done.saturating_sub(1);
    waiting
}

/// The same occurrence order as the Session rows. A link inside a scene never counts.
fn plan_links(
    body: &str,
    events: &[timeline::Event],
    session: Option<Uuid>,
    targets: &Targets,
    runs: &SavedRuns,
) -> Vec<(crate::sessions::PlanLink, Target, bool)> {
    let mut played = played_in(events, session, targets, runs, false);
    crate::sessions::plan_entries_in(body, &crate::sessions::headings(body))
        .into_iter()
        .filter(|entry| entry.is_fight_line(targets))
        .flat_map(|entry| entry.fights(targets))
        .filter_map(|(link, found)| {
            let waiting = take_played(&mut played, targets, &found);
            Some((link, *found.one()?, waiting))
        })
        .collect()
}

/// The note's words with a plan line before the first line still to come, so that its fight is
/// the next row. With nothing to come, it goes at the plan's end. Read back (`inserted_in`, also in
/// `insert_in_plan`): `Err` when the line would not show in the plan.
fn plan_first(
    body: &str,
    line: &str,
    events: &[timeline::Event],
    session: Option<Uuid>,
    targets: &Targets,
    runs: &SavedRuns,
) -> Result<String, crate::sessions::NotShown> {
    let mut words = body.to_owned();
    match plan_links(body, events, session, targets, runs)
        .into_iter()
        .find(|(_, _, waiting)| *waiting)
    {
        Some((link, _, _)) => {
            let at = link.line.start;
            words.insert_str(at, &format!("{line}\n"));
            crate::sessions::inserted_in(&words, crate::sessions::PLAN, at..at + line.len())?;
        }
        None => insert_in_plan(&mut words, line)?,
    }
    Ok(words)
}

/// The plan line of `Plan “<name>”`: the link, and the mark of the journey and the check it was
/// clicked on, so that starting the fight plays it at that check (F9, W5-D1).
fn road_plan_line(book: &Book, journey: &str, chosen: &checks::Planned) -> String {
    let mark = book
        .events()
        .iter()
        .find(|event| event.id == journey)
        .and_then(|event| event.checks.iter().find(|check| chosen.on(check)))
        .and_then(|check| checks::RoadMark::new(journey, check));
    match mark {
        Some(mark) => format!("- [[{}]] {}", chosen.name, mark.comment()),
        None => format!("- [[{}]]", chosen.name),
    }
}

/// The entering fight and the campaign index for both reads of its journey mark.
pub struct RoadFight {
    pub source: Option<Uuid>,
    pub name: String,
    pub targets: Arc<Targets>,
    pub runs: SavedRuns,
}

/// Journey checks compare resolved files, even when the plan and the check spell a link differently.
#[derive(Default)]
pub struct JourneyPlan {
    pub(super) targets: Arc<Targets>,
    pub(super) coming: std::collections::HashSet<Target>,
}

impl JourneyPlan {
    pub fn get(&self, name: &str) -> Option<bool> {
        self.targets
            .resolve(name)
            .one()
            .map(|target| self.coming.contains(target))
    }

    fn read(
        body: &str,
        events: &[timeline::Event],
        session: Option<Uuid>,
        targets: &Arc<Targets>,
        runs: &SavedRuns,
    ) -> Self {
        let mut coming: std::collections::HashSet<_> =
            plan_links(body, events, session, targets, runs)
                .into_iter()
                .filter(|(_, _, waiting)| *waiting)
                .map(|(_, target, _)| target)
                .collect();
        for name in crate::sessions::linked_names_in(body, &crate::sessions::headings(body)) {
            if let Resolved::One(group @ Target::Group(_)) = targets.resolve(&name) {
                coming.insert(group);
            }
        }
        Self {
            targets: targets.clone(),
            coming,
        }
    }
}

/// Row 123: `Plan “<name>”`, done: the journey and the check it was clicked on, the note it
/// wrote (its session, its label and its file), the line it wrote and that note's Undo. Kept in
/// one `design::Results` store (`Travel::planned`) that both readers, the Session plan and
/// Timeline, read. It lasts while the note's words are what the act left, as every note act's
/// Undo does. Once its Undo was refused (R45), its Undo is never offered again: the refusal
/// stays until its own events end it, among them the line leaving the note.
struct PlannedLine {
    /// The source of the note's words that the result last held at (`follow_plan_line`): the
    /// draft's revision, or the disk generation. Taken right after the act.
    seen: NoteSource,
    /// The owner: the campaign the act was made in. The result ends when the campaign changes
    /// or the session's note leaves the folder (`Sessions::planned`).
    campaign: Option<Uuid>,
    journey: String,
    chosen: checks::Planned,
    note: Uuid,
    /// The session's label at the act (`Session 1: The Crossing`), for its answers: never the
    /// label of the session selected now.
    session: String,
    /// What tells this line apart from a line that reads alike (the same fight in a session of
    /// the same label), made at `record` and kept on the entry: its journey's label, then a
    /// number (`Travel · 2`). `None` when no other line reads alike then.
    apart: Option<String>,
    /// Its number among lines that read alike and share the journey's label (1 for the first).
    ordinal: u32,
    /// The journey's label at the act.
    journey_label: String,
    /// The plan line as the act wrote it: a refused answer ends when the note no longer holds it.
    line: String,
    path: std::path::PathBuf,
    undo: NoteUndo,
}

/// The owner of a plan line's result and of its refused Undo: the object of the act, the
/// campaign, the session's note and the journey. A new plan line for the same note and journey
/// replaces it; one for another note or journey stands beside it, and neither ends the other's
/// answer.
#[derive(Clone, PartialEq, Eq)]
struct PlanLineOwner {
    campaign: Option<Uuid>,
    note: Uuid,
    journey: String,
}

design::results::result_scope!(PlanLineOwner, campaign: Option<Uuid>);

impl design::results::Kept for PlannedLine {
    type Owner = PlanLineOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> PlanLineOwner {
        PlanLineOwner {
            campaign: self.campaign,
            note: self.note,
            journey: self.journey.clone(),
        }
    }
}

/// A plan line's result words and its Undo step. Alone in its footer: `“Shrine of Cinders” is
/// in the plan.` and `Undo add Shrine of Cinders`. Beside other plan lines (`several`), each names
/// its session, and what the entry keeps to tell it apart (`PlannedLine::apart`), so the DM can
/// tell which note a control changes: `“Shrine of Cinders” is in the plan of Session 1: Road.`
/// and `Undo add plan line for Shrine of Cinders in Session 1: Road`. The told-apart part is
/// kept whole by every fit of the Undo (`UndoStep::tell_apart`).
fn plan_line_words(planned: &PlannedLine, several: bool) -> (Sentence, UndoStep) {
    if !several {
        return (
            as_sentence(&planned.chosen.words()),
            UndoStep::of(Verb::Add, planned.chosen.name.as_str()),
        );
    }
    let step = UndoStep::of(Verb::Add, "plan line");
    let (name, place) = (&planned.chosen.name, plan_line_place(planned));
    let words = as_sentence(&format!("“{name}” is in the plan of {place}."));
    (words, step.tell_apart(format!("for {name} in {place}")))
}

/// What tells a new plan line apart from the lines that read alike (`alike`: each one's journey
/// label, number and stored words): nothing when there is none; else its journey's label; else,
/// when another alike line has that label, the label and the next number. The words are then
/// compared with the stored words of every alike line, and the number goes on until no line has
/// them (review N6: a journey titled `Travel · 2` meets the numbered `Travel · 2`). Lines already
/// kept never change their words.
fn told_apart(journey_label: &str, alike: &[(&str, u32, Option<&str>)]) -> (Option<String>, u32) {
    if alike.is_empty() {
        return (None, 1);
    }
    let same = alike
        .iter()
        .filter(|(label, ..)| *label == journey_label)
        .map(|(_, ordinal, _)| *ordinal)
        .max();
    let (mut apart, mut ordinal) = match same {
        None => (journey_label.to_owned(), 1),
        Some(last) => (format!("{journey_label} · {}", last + 1), last + 1),
    };
    while alike
        .iter()
        .any(|(.., taken)| *taken == Some(apart.as_str()))
    {
        ordinal += 1;
        apart = format!("{journey_label} · {ordinal}");
    }
    (Some(apart), ordinal)
}

/// The session's label, then what tells the line apart: `Session 1: Road · Travel · 2`.
fn plan_line_place(planned: &PlannedLine) -> String {
    match &planned.apart {
        Some(apart) => format!("{} · {apart}", planned.session),
        None => planned.session.clone(),
    }
}

impl PlannedLine {
    /// The answer to a refused Undo of this line (R45): what was not done, to which fight, in
    /// which session, why, and the one next step, by hand. Its Undo is not offered again.
    fn refusal(&self, fault: &ActFault, unreadable: bool) -> design::results::Refusal {
        use design::results::{
            Cause, Change, FailedAct, Fallback, File, Kind, Name, Recovery, Refusal, Thing,
        };
        let what = Thing::new(
            Kind::PlanLine,
            Name::new(self.chosen.name.as_str()).unwrap_or(Name::fallback(Fallback::ThisFight)),
        );
        let from =
            Name::new(self.session.as_str()).unwrap_or(Name::fallback(Fallback::ThatSession));
        let file = File::SessionNote;
        let cause = match fault {
            ActFault::LineChanged => Cause::Changed(file),
            ActFault::Changed => Cause::Conflict(file),
            ActFault::Missing if unreadable => Cause::Unreadable(file),
            ActFault::Missing => Cause::Gone(file),
            ActFault::OtherNote => Cause::Replaced(file),
            ActFault::Unreadable => Cause::Unreadable(file),
            // Only a draft of its own reaches here: it was dropped, so the file still holds the
            // line.
            ActFault::NotSaved(..) | ActFault::KeptInDraft(_) | ActFault::TypingNotSaved(_) => {
                Cause::NotSaved(file)
            }
            // An Undo puts back bytes; it reads nothing back. The note act's own cause.
            ActFault::NotShown(_) => super::kept::note_cause(fault, true).0,
        };
        Refusal::new(
            FailedAct::NotRemoved { what, from },
            cause,
            Recovery::ByHand {
                file,
                change: Change::RemovePlanLine,
            },
        )
    }
}

/// Row 123, point 2: a session note that no draft holds, as the periodic disk check last read
/// it: its campaign and file, its words, and a count that changes only when the words do.
struct Watched {
    campaign: Option<Uuid>,
    path: std::path::PathBuf,
    body: Option<String>,
    generation: u64,
    /// The disk check (`Sessions::last_check`) that read it.
    tick: Option<DiskLook>,
}

/// Where a note's words come from for Timeline: the open draft (its revision), or the file as
/// the last disk check read it (its generation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteSource {
    Draft(u64),
    Disk(u64),
}

/// The result of a plan line's act that wrote nothing, before its cause.
const NOT_ADDED: &str = "Plan line not added.";

/// What a plan line's write did.
enum Written {
    /// The fight is already to come in the words as they are now: nothing was written.
    Already,
    Done(Result<NoteUndo, ActFault>),
}

/// Row 123, point 3: `Plan “<name>”`'s line into `draft`, through the note's checked path
/// (`Apply::Now`: it follows the disk first). The words as they are then decide, by the offer's
/// own reader: a fight still to come there gets no second line.
fn write_plan_line(
    draft: &mut crate::sessions::Draft,
    note: Uuid,
    book: &Book,
    journey: &str,
    chosen: &checks::Planned,
    targets: &Arc<Targets>,
    runs: &SavedRuns,
) -> Written {
    let line = road_plan_line(book, journey, chosen);
    let mut already = false;
    let mut not_shown = None;
    let written = draft.apply(note, Apply::Now, |words| {
        let plan = JourneyPlan::read(words, book.events(), Some(note), targets, runs);
        if plan.get(&chosen.name) == Some(true) {
            already = true;
            return None;
        }
        plan_first(words, &line, book.events(), Some(note), targets, runs)
            .map_err(|why| not_shown = Some(why))
            .ok()
    });
    if already {
        Written::Already
    } else {
        Written::Done(crate::sessions::with_shown(written, not_shown))
    }
}

/// Timeline puts a refused Undo in the list even with an event open.
#[derive(Default)]
struct PlanRows {
    live: Vec<design::results::Position>,
    refused: Vec<design::results::Position>,
}

/// A journey's encounter checks in the plan: typed rolls and the plan line's Undo.
/// The Timeline book owns the length being typed and the journey's last result.
#[derive(Default)]
pub(super) struct Travel {
    pub(super) block: checks::State,
    /// The open journey's start on the clock, while the Timeline is as it was: its count of
    /// changes, the event, its place in the list, and the minute.
    start: Option<(u64, String, Option<usize>, Option<u64>)>,
    pub(super) focus_length: bool,
    /// `Plan “<name>”`: the journey, the name and the check it was clicked on, and the note's
    /// Undo, with its order and the refusal of its last Undo. It lasts while the note's words are
    /// what the act left, as every note act's Undo does; a page change keeps it. The one store
    /// both readers read.
    planned: design::Results<PlanLineOwner, PlannedLine>,
    footer: design::results::FooterIndex<(Option<Uuid>, Option<Option<Uuid>>), PlanRows>,
    /// Row 123: the plan that Timeline's open journey offers to, while its session, its note,
    /// the Timeline and the campaign's names are as they were.
    journey_plan: Option<(JourneyKey, Arc<JourneyPlan>)>,
    /// Row 123, point 2: the session notes Timeline reads that no draft holds, by session.
    watched: BTreeMap<Uuid, Watched>,
    /// The last generation a watched note was given.
    generation: u64,
    /// The campaign and the folder's listing (`Sessions::notes_revision`) that the plan lines'
    /// owners were last checked against (`reconcile_plan_owners`).
    owners_seen: Option<(Option<Uuid>, u64)>,
    /// The Timeline revision that the plan lines' journeys were last checked against
    /// (`end_plan_answers_of_lost_journeys`).
    journeys_seen: Option<crate::design::memo::Revision>,
    /// What the plan lines' results were last followed at (`follow_plan_line`): the campaign,
    /// the selection, the open draft's revision and the disk check. Any change of the store or
    /// of a watched note's words forgets it.
    followed: Option<FollowKey>,
}

impl Travel {
    /// `planned` changed, or what a look at it read: the next look walks it again.
    fn forget_look(&mut self) {
        self.followed = None;
    }
}

/// The label of the journey `id` (`Ford crossing`), for its plan line's told-apart words.
fn journey_label(book: &Book, id: &str) -> String {
    let days = timeline::day_numbers(book.events());
    book.events()
        .iter()
        .position(|event| event.id == id)
        .map_or_else(String::new, |at| book.events()[at].label(days[at]))
}

/// See `Travel::followed`.
type FollowKey = (
    Option<Uuid>,
    Option<Uuid>,
    Option<(u64, bool)>,
    Option<DiskLook>,
);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: how many times a plan line's owners (notes, journeys) were looked up. An
    /// unchanged frame looks up none.
    pub(super) static PLAN_OWNER_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Tests: how many times the plan lines' results were walked to follow their notes.
    pub(super) static PLAN_FOLLOW_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What Timeline's view of a session plan is read from: the campaign, the session and its file,
/// the note's words (`NoteSource`), the Timeline's count of changes, and the read of the
/// campaign's names.
type JourneyKey = (
    Option<Uuid>,
    Uuid,
    std::path::PathBuf,
    NoteSource,
    u64,
    Option<Uuid>,
    Option<design::memo::Revision>,
);

const REWARDS_BLOCKED: &str = "Splat cannot read this fight’s run, so its rewards are not known.";
/// Why `Undo add rewards` wrote nothing when the note's rewards record ended: another write of
/// the file came after the Add (typing, another act, a reload).
const REWARDS_UNDO_ENDED: &str = "The note changed after they were added.";

/// Why an `Undo add rewards` wrote nothing.
fn undo_refusal(fault: &RewardsFault) -> &'static str {
    match fault {
        RewardsFault::Act(ActFault::LineChanged) => REWARDS_UNDO_ENDED,
        RewardsFault::Act(fault) => fault.words(),
        RewardsFault::NotRead(why) => why,
    }
}

/// What the DM pressed for a played fight: `Add rewards`, or `Undo rewards`, by its event.
#[derive(Clone, Debug, PartialEq)]
pub enum RewardsAct {
    Add(String, Uuid),
    Undo(String),
}

/// One `Add rewards` that holds: the block as it left it, and the words of its result. Its Undo
/// is the draft's rewards record (`Draft::undo_rewards`).
struct RewardsDone {
    ticket: design::results::Ticket,
    written: crate::sessions::RewardsBlock,
    /// `XP 400, as in your last rewards.`, or the words for no XP or a choice not known.
    choice: String,
    with_xp: bool,
    not_rolled: usize,
    unknown: u64,
    /// The fight's name as the act read it, so the footer searches no DM data each frame
    /// (review of PR 296, item 1).
    fight: String,
}

/// A played fight's name for its rewards result and fault, read once at the act.
fn fight_name(event: &timeline::Event) -> String {
    #[cfg(any(test, feature = "test-support"))]
    FIGHT_NAME_READS.with(|reads| reads.set(reads.get() + 1));
    event.title.clone()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times a rewards act read a fight's name from the Timeline.
    static FIGHT_NAME_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the selected note says now, read once for each revision of its draft.
struct RewardsSeen {
    revision: u64,
    /// The Timeline IDs that a list line starts with: those fights say `In notes`.
    listed: crate::sessions::ListedLoot,
    /// The XP lines' sum and how many fights it sums.
    tonight: (u64, usize),
}

/// The rewards record (F7) in the plan. Each result is kept by its session note's ID and its
/// fight, and shows in the plan's message footer, naming the fight, while its block stands as
/// the act left it (round 27 FN1, FK3, SK2): the fight's row keeps only `✓ In notes`. Another
/// act, another session or another page leaves it.
#[derive(Default)]
pub(super) struct Rewards {
    /// A fight can span game nights. The DM chooses before adding to one of them.
    destination: Option<(Uuid, Uuid)>,
    choices: Option<RewardDestinations>,
    without_xp: std::collections::BTreeSet<RewardsOwner>,
    /// The exact undo record lives in the draft. Only a saved record can leave the editor.
    parked: BTreeMap<Uuid, crate::sessions::Draft>,
    done: BTreeMap<RewardsOwner, RewardsDone>,
    /// Each result of `done` in the plan's store: its footer order (issued at the act, so the
    /// footer lists results newest first) and its Undo's ticket.
    marks: design::Results<RewardsOwner, RewardsMark>,
    rows: design::results::FooterIndex<Uuid>,
    /// What an act could not do: the note, the fight, the whole words (with the fight's name,
    /// read at the act), the draft's revision it met, and its tone (R41: a run folder's cause
    /// keeps its own). A change of the note ends it.
    fault: Option<(RewardsOwner, String, Option<u64>, Severity)>,
    seen: Option<RewardsSeen>,
}

/// Whose rewards result it is: the note the act wrote in, and the played fight's event. A note's
/// ID is its own in every campaign.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RewardsOwner {
    note: Uuid,
    event: String,
}

design::results::result_scope!(RewardsOwner, ());

/// A rewards result in the plan's store: its owner only. Its words and its Undo come from
/// `Rewards::done`, which ends it.
struct RewardsMark(RewardsOwner);

impl design::results::Kept for RewardsMark {
    type Owner = RewardsOwner;
    // Its block no longer stands as the act left it, or its Undo was done (`Rewards::see`).
    // The note's own words end it, when the draft reads them.
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> RewardsOwner {
        self.0.clone()
    }
}

impl Rewards {
    pub(super) fn park(&mut self, id: Uuid, draft: crate::sessions::Draft) {
        if !draft.is_waiting()
            && draft
                .record_now()
                .is_some_and(|record| !record.live.is_empty())
        {
            self.parked.insert(id, draft);
        } else {
            self.parked.remove(&id);
        }
    }

    pub(super) fn open(
        &mut self,
        note: &crate::sessions::Note,
    ) -> Result<crate::sessions::Draft, String> {
        if self
            .fault
            .as_ref()
            .is_some_and(|(owner, _, _, _)| owner.note == note.id)
        {
            self.fault = None;
        }
        if let Some(mut draft) = self.parked.remove(&note.id)
            && draft.follow_rewards(note)
        {
            return Ok(draft);
        }
        crate::sessions::Draft::open(&note.path, note.id)
    }

    /// Read the selected note again when its draft changed; a result whose block no longer
    /// stands as the act left it ends.
    pub(super) fn see(
        &mut self,
        draft: Option<&crate::sessions::Draft>,
        session: Option<Uuid>,
        book: &Book,
    ) {
        let (Some(draft), Some(note)) = (draft, session) else {
            self.seen = None;
            return;
        };
        if self
            .seen
            .as_ref()
            .is_some_and(|seen| seen.revision == draft.revision())
        {
            return;
        }
        let fights = played_fights(book);
        let mut ended = Vec::new();
        self.done.retain(|owner, done| {
            let holds =
                owner.note != note || crate::sessions::rewards_stand(&draft.body, &done.written);
            if !holds {
                ended.push(owner.clone());
            }
            holds
        });
        for owner in &ended {
            self.marks.owner_changed(owner);
        }
        self.seen = Some(RewardsSeen {
            revision: draft.revision(),
            listed: crate::sessions::listed_loot(&draft.body),
            tonight: crate::sessions::xp_in_note(&draft.body, &|id| fights.contains(id)),
        });
    }

    pub(super) fn listed(&self, event: &str) -> bool {
        self.seen
            .as_ref()
            .is_some_and(|seen| seen.listed.contains_key(event))
    }

    /// The note's rewards results and its fault, in the plan's message footer, each naming its
    /// fight by the name the act read. Results with their Undo go newest first among the
    /// footer's results; the fault is a notice until the note changes.
    fn in_footer<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::SessionAct>,
        note: Uuid,
        revision: Option<u64>,
    ) {
        if let Some((owner, words, met, severity)) = &self.fault
            && (owner.note, *met) == (note, revision)
        {
            messages.outcome(FaultMessage::new(&PlanFault::Toned(
                as_sentence(words),
                *severity,
            )));
        }
        if revision.is_none() {
            return;
        }
        let rows = self.rows.get(self.marks.revision(), note, || {
            self.marks
                .positions(&())
                .filter_map(|(at, shown)| (shown.value().0.note == note).then_some(at))
                .collect()
        });
        for shown in self.marks.visible(frame, &rows) {
            let owner = &shown.value().0;
            let event = &owner.event;
            let Some(done) = self.done.get(owner) else {
                continue;
            };
            let fight = &done.fight;
            let mut words = format!(
                "Rewards for “{fight}” added under Loot and rewards. {}",
                done.choice
            );
            if done.with_xp
                && let Some(RewardsSeen {
                    tonight: (xp, fights @ 1..),
                    ..
                }) = &self.seen
            {
                words.push_str(&format!(
                    " XP this session: {} for {fights} {}.",
                    crate::encounter_run::grouped_number(*xp),
                    if *fights == 1 { "fight" } else { "fights" }
                ));
            }
            match done.not_rolled {
                0 => {}
                1 => words.push_str(" 1 loot roll was not made."),
                n => words.push_str(&format!(" {n} loot rolls were not made.")),
            }
            match done.unknown {
                0 => {}
                1 => words.push_str(" 1 award is not known."),
                n => words.push_str(&format!(" {n} awards are not known.")),
            }
            let undo = pressed(FooterAct::Rewards(RewardsAct::Undo(event.clone())));
            messages.kept(shown.outcome(frame, |_| {
                Said::new(as_sentence(&words))
                    .undo(UndoStep::of(Verb::Add, "rewards").pressed_as(undo))
                    .into()
            }));
        }
    }
}

/// A fight's rewards block: its reference, then under it the XP line, when it has one, and
/// each loot line.
fn rewards_block(reference: &str, xp: Option<&str>, loot: &[String]) -> String {
    let mut block = format!("- {reference}\n");
    for line in xp.into_iter().chain(loot.iter().map(String::as_str)) {
        block.push_str(&format!("  - {line}\n"));
    }
    block
}

/// The words of an `Add rewards` result for its XP choice, from the newest block before it.
fn rewards_choice(with_xp: Option<bool>, xp: u64) -> String {
    match with_xp {
        Some(true) => format!("{}, as in your last rewards.", crate::difficulty::xp_words(xp)),
        Some(false) => "No XP, as in your last rewards.".to_owned(),
        None => "XP line added. Delete it in the note to leave XP out from now on.".to_owned(),
    }
}

/// The Timeline IDs of the fights that were played: a reference to another event is not a
/// rewards block.
fn played_fights(book: &Book) -> std::collections::BTreeSet<String> {
    book.events()
        .iter()
        .filter(|event| event.run.is_some())
        .map(|event| event.id.clone())
        .collect()
}

/// The ended fight uses the same result as the plan. The press carries its displayed owner
/// and, for Undo, the ticket of the exact write.
pub struct RunRewards {
    pub session: String,
    pub recorded: Option<Arc<crate::sessions::RecordedRewards>>,
    pub include_xp: bool,
    pub status: RewardStatus,
    pub notice: Option<String>,
    owner: RewardsOwner,
    pub run: Uuid,
    undo: Option<Box<design::outcome::plain::PlainLine<()>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RewardStatus {
    Available,
    InDraft,
    InNotes,
}

impl RunRewards {
    pub fn note(&self) -> Uuid {
        self.owner.note
    }

    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    pub fn undo_order(&self) -> Option<design::ResultOrder> {
        self.undo.as_ref()?.ticket_order()
    }
}

/// A duplicated run reference cannot decide which event gets the block.
fn reward_event(book: &mut Book, run: Uuid) -> Result<Option<usize>, String> {
    if let Some(why) = book.unreadable() {
        return Err(why.to_owned());
    }
    let mut entries = book.run_events().of_run(run);
    let first = entries.next().map(|(at, _)| at);
    if entries.next().is_some() {
        return Err(
            "Several Timeline events name this fight. Keep one before adding rewards.".into(),
        );
    }
    Ok(first)
}

type SessionLabels = Arc<[(Uuid, String)]>;

struct RewardDestinations {
    run: Uuid,
    inputs: (
        design::memo::Revision,
        design::memo::Revision,
        u64,
        Option<u64>,
    ),
    labels: SessionLabels,
    target: Option<Uuid>,
}

pub enum RewardRow {
    Choose(SessionLabels),
    Ready(RunRewards, Option<SessionLabels>),
}

impl Sessions {
    pub fn gv_set_reward_xp(&mut self, run: Uuid, note: Uuid, include: bool, book: &mut Book) {
        if let Ok(Some(at)) = reward_event(book, run) {
            let owner = RewardsOwner {
                note,
                event: book.events()[at].id.clone(),
            };
            if include {
                self.rewards.without_xp.remove(&owner);
            } else {
                self.rewards.without_xp.insert(owner);
            }
        }
    }

    pub fn gv_choose_reward_session(&mut self, run: Uuid, note: Uuid) {
        self.rewards.destination = Some((run, note));
        self.rewards.choices = None;
    }

    /// A continuation can have more than one destination. A single existing block
    /// identifies its note, even after a restart. Never choose by the active session.
    fn reward_destinations(
        &mut self,
        run: Uuid,
        event: &timeline::Event,
        shape: design::memo::Revision,
    ) -> &RewardDestinations {
        let inputs = (
            shape,
            self.notes.revision(),
            self.folder_read.words_revision(),
            self.draft.as_ref().map(|d| d.revision()),
        );
        if self
            .rewards
            .choices
            .as_ref()
            .is_none_or(|old| old.run != run || old.inputs != inputs)
        {
            let mut labels = Vec::new();
            let mut listed = Vec::new();
            let mut target = None;
            for id in event.sessions().flatten() {
                let Some(note) = self.gv_note_of(id).filter(|note| note.also.is_empty()) else {
                    continue;
                };
                labels.push((id, note.label()));
                if self.rewards.destination == Some((run, id)) {
                    target = Some(id);
                }
                let in_note = match self.draft.as_ref().filter(|_| self.selected == Some(id)) {
                    Some(draft) => {
                        crate::sessions::listed_references(&draft.body).contains(&event.id)
                    }
                    None => self.folder_read.lists_event(id, &event.id) == Some(true),
                };
                if in_note {
                    listed.push(id);
                }
            }
            if let [only] = listed.as_slice() {
                target.get_or_insert(*only);
            }
            self.rewards.choices = Some(RewardDestinations {
                run,
                inputs,
                labels: labels.into(),
                target,
            });
        }
        self.rewards.choices.as_ref().expect("read above")
    }

    pub fn gv_run_rewards(
        &mut self,
        book: &mut Book,
        run: Uuid,
    ) -> Result<Option<RewardRow>, String> {
        let Some(at) = reward_event(book, run)? else {
            return Ok(None);
        };
        let event = &book.events()[at];
        let mut sessions = event.sessions().flatten();
        let Some(first) = sessions.next() else {
            return Ok(None);
        };
        let (note, choices) = if sessions.next().is_some() {
            let choices = self.reward_destinations(run, event, book.shape_revision());
            if choices.labels.is_empty() {
                return Err("Check the session files before adding rewards.".into());
            }
            let Some(note) = choices.target else {
                return Ok(Some(RewardRow::Choose(choices.labels.clone())));
            };
            (note, Some(choices.labels.clone()))
        } else {
            (first, None)
        };
        let owner = RewardsOwner {
            note,
            event: event.id.clone(),
        };
        let id = owner.note;
        let note = self
            .gv_note_of(id)
            .ok_or("This fight’s session note is missing.")?;
        let session = note.label();
        if !note.also.is_empty() {
            return Err(format!(
                "Several files claim {session}. Keep one before adding rewards."
            ));
        }
        let editor = self.draft.as_ref().filter(|_| self.selected == Some(id));
        let recorded = if let Some(draft) = editor {
            self.rewards.see(Some(draft), Some(id), book);
            self.rewards
                .seen
                .as_ref()
                .and_then(|seen| seen.listed.get(&owner.event).cloned())
        } else {
            self.folder_read
                .event_loot(id)
                .ok_or_else(|| format!("Splat cannot read {session}."))?
                .get(&owner.event)
                .cloned()
        };
        let listed = recorded.is_some();
        let notice = self
            .rewards
            .fault
            .as_ref()
            .filter(|(key, _, met, _)| {
                key == &owner && *met == editor.map(|draft| draft.revision())
            })
            .map(|(_, words, _, _)| words.clone())
            .or_else(|| {
                editor
                    .filter(|d| d.is_waiting())
                    .and_then(|draft| draft.save_notice())
                    .filter(|why| !why.is_empty())
            });
        let undo = self
            .rewards
            .done
            .get(&owner)
            .filter(|_| listed)
            .and_then(|done| self.rewards.marks.get_by(&done.ticket))
            .map(|shown| {
                shown
                    .outcome(&PaneFrame::new(), |_| {
                        Said::new(as_sentence("Rewards added."))
                            .undo(UndoStep::of(Verb::Add, "rewards").pressed_as(()))
                            .into()
                    })
                    .into_plain()
            })
            .map(Box::new);
        Ok(Some(RewardRow::Ready(
            RunRewards {
                recorded,
                include_xp: !self.rewards.without_xp.contains(&owner),
                status: if !listed {
                    RewardStatus::Available
                } else if editor.is_some_and(|d| d.is_waiting()) {
                    RewardStatus::InDraft
                } else {
                    RewardStatus::InNotes
                },
                session,
                notice,
                owner,
                run,
                undo,
            },
            choices,
        )))
    }

    pub fn gv_press_run_rewards(
        &mut self,
        shown: &RunRewards,
        book: &mut Book,
        directory: Option<&Path>,
        expected: Option<&splat_session_records::rewards::Rewards>,
    ) {
        let owner = &shown.owner;
        if shown.status != RewardStatus::Available {
            if let Some(press) = shown.undo.as_ref().and_then(|line| line.press_undo())
                && let Some(ticket) = press.ticket
            {
                self.undo_rewards(ticket, owner);
            }
        } else {
            self.add_fight_rewards(
                owner,
                shown.run,
                book,
                directory,
                RewardFrom::Fight(expected, shown.include_xp),
            );
        }
    }

    fn undo_rewards(&mut self, ticket: design::results::Ticket, owner: &RewardsOwner) {
        let mut marks = std::mem::take(&mut self.rewards.marks);
        marks
            .undo_by(ticket, |mark| {
                if mark.0 != *owner {
                    return Err(());
                }
                self.write_rewards(owner, None);
                if self.rewards.done.contains_key(owner) {
                    Err(())
                } else {
                    Ok(())
                }
            })
            .ok();
        self.rewards.marks = marks;
    }

    fn reward_fault(&mut self, owner: &RewardsOwner, why: String, severity: Severity) {
        let revision = self.session_draft(owner.note).map(|draft| draft.revision());
        self.rewards.fault = Some((owner.clone(), why, revision, severity));
    }

    fn add_fight_rewards(
        &mut self,
        owner: &RewardsOwner,
        run: Uuid,
        book: &mut Book,
        directory: Option<&Path>,
        origin: RewardFrom<'_>,
    ) {
        // A pending edit elsewhere can pin an old Timeline in memory after a sync.
        // A matching event in that old copy is not proof of the current destination.
        let current = book.read_if_changed();
        if current && book.event_unsaved(&owner.event) {
            book.save();
        }
        let at = reward_event(book, run).ok().flatten().filter(|at| {
            let event = &book.events()[*at];
            current
                && event.id == owner.event
                && event.is_in(Some(owner.note))
                && book.event_not_saved(&owner.event).is_none()
        });
        let Some(at) = at else {
            self.reward_fault(
                owner,
                "Check the fight’s session in Timeline before adding rewards.".into(),
                Severity::NeedsFixing,
            );
            return;
        };
        let fight = fight_name(&book.events()[at]);
        let fail = |why: &str| format!("Rewards for “{fight}” not added. {why}");
        let blocked = || (REWARDS_BLOCKED.to_owned(), Severity::NeedsFixing);
        let read = || {
            let directory = directory.ok_or_else(blocked)?;
            let campaign = self.campaign.as_ref().ok_or_else(blocked)?.id;
            let path = crate::encounter_run::find_run_typed(directory, campaign, run).map_err(
                |fault| match fault {
                    crate::encounter_run::FindRunFault::Folder(folder) => {
                        (folder.message(), folder.severity())
                    }
                    crate::encounter_run::FindRunFault::File(_) => blocked(),
                },
            )?;
            splat_session_records::rewards::rewards(&path, campaign, run).map_err(|_| blocked())
        };
        let found = match read() {
            Ok(found) if !matches!(origin, RewardFrom::Fight(Some(shown), _) if *shown != found) => {
                found
            }
            Ok(_) => {
                self.reward_fault(
                    owner,
                    fail("The saved rewards differ from this run."),
                    Severity::NeedsFixing,
                );
                return;
            }
            Err((why, severity)) => {
                self.reward_fault(owner, fail(&why), severity);
                return;
            }
        };
        let reference =
            timeline::reference(&book.events()[at], timeline::day_numbers(book.events())[at]);
        self.write_rewards(
            owner,
            Some(RewardAdd {
                origin,
                found,
                reference,
                fight,
                book,
            }),
        );
    }

    /// Only the note that owns this event participates. A second note can have unsaved edits
    /// or a conflict and stays open, with its caret, history and save timer intact.
    fn write_rewards(&mut self, owner: &RewardsOwner, add: Option<RewardAdd<'_>>) {
        let note = owner.note;
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let notes = crate::sessions::list_notes(&folder);
        let Some(file) = notes
            .iter()
            .find(|file| file.id == note && file.also.is_empty())
        else {
            self.reward_fault(
                owner,
                "Check the session folder. The note is missing or has more than one copy.".into(),
                Severity::NeedsFixing,
            );
            self.refresh();
            return;
        };
        let earlier = add
            .as_ref()
            .filter(|add| matches!(add.origin, RewardFrom::Plan))
            .map_or_else(Vec::new, |_| {
                crate::sessions::earlier_from(&folder, note, &notes)
            });
        if let Some(draft) = self.draft.as_mut().filter(|_| self.selected == Some(note)) {
            if draft.path != file.path && !draft.follow_rewards(file) {
                self.reward_fault(
                    owner,
                    "The session note moved. Open it again before changing rewards.".into(),
                    Severity::NeedsFixing,
                );
                return;
            }
            if let Some(byte) = self.rewards.apply(owner, draft, add, earlier, true) {
                self.caret_to_show = draft.body.place_now(byte..byte).map(|place| (note, place));
            }
            return;
        }

        let mut draft = match self.rewards.open(file) {
            Ok(draft) => draft.in_campaign(self.campaign_root().as_deref()),
            Err(why) => {
                self.reward_fault(owner, why, Severity::NeedsFixing);
                return;
            }
        };
        // A failed offscreen act is never queued for later. Only the editor can own
        // a pending write. Its predecessor's Undo still holds if no byte changed.
        let before = draft.record_now().map(|_| draft.clone());
        self.rewards.apply(owner, &mut draft, add, earlier, false);
        if !draft.is_waiting() {
            self.rewards.park(note, draft);
        } else if let Some(before) = before {
            self.rewards.park(note, before);
        }
        self.read_note_again(note, &file.path);
        self.played_plan = None;
        self.last_time = None;
    }
}

enum RewardFrom<'a> {
    Plan,
    Fight(Option<&'a splat_session_records::rewards::Rewards>, bool),
}

struct RewardAdd<'a> {
    origin: RewardFrom<'a>,
    found: splat_session_records::rewards::Rewards,
    reference: String,
    fight: String,
    book: &'a Book,
}

impl Rewards {
    fn apply(
        &mut self,
        owner: &RewardsOwner,
        draft: &mut crate::sessions::Draft,
        add: Option<RewardAdd<'_>>,
        earlier: Vec<Option<String>>,
        selected: bool,
    ) -> Option<usize> {
        let note = owner.note;
        let event = &owner.event;
        self.fault = None;
        let mut report = |draft: &crate::sessions::Draft, words| {
            self.fault = Some((
                owner.clone(),
                words,
                selected.then(|| draft.revision()),
                Severity::NeedsFixing,
            ));
        };
        let Some(RewardAdd {
            origin,
            found,
            reference,
            fight,
            book,
        }) = add
        else {
            let fight = &self.done.get(owner)?.fight;
            let result = draft.undo_rewards(note, event);
            // A failed write in a closed note leaves the block and its Undo intact.
            if !selected && draft.is_waiting() {
                report(
                    draft,
                    format!("Rewards for “{fight}” not taken back. {NOT_SAVED}"),
                );
                return None;
            }
            match result {
                Ok(Some(why)) if !selected => report(draft, why),
                Err(fault) => report(
                    draft,
                    format!(
                        "Rewards for “{fight}” not taken back. {}",
                        undo_refusal(&fault)
                    ),
                ),
                Ok(_) => {}
            }
            self.done.remove(owner);
            return None;
        };
        let fault = |words: &str| format!("Rewards for “{fight}” not added. {words}");
        let (xp, xp_sum, unknown) = found.xp_line();
        let mut made = None;
        let mut listed = false;
        let result = draft.add_rewards(note, |text| {
            // Put there on disk a moment ago: the row then says `In notes`.
            if crate::sessions::listed_references(text).contains(event) {
                listed = true;
                return None;
            }
            let with_xp = match origin {
                RewardFrom::Fight(_, include) => Some(include),
                RewardFrom::Plan => {
                    let fights = played_fights(book);
                    let notes =
                        std::iter::once(Some(text)).chain(earlier.iter().map(Option::as_deref));
                    crate::sessions::rewards_with_xp(notes, &|id| fights.contains(id))
                }
            };
            let xp_shown = (with_xp != Some(false)).then_some(xp.as_str());
            let written = crate::sessions::RewardsBlock {
                id: event.clone(),
                block: rewards_block(&reference, xp_shown, &found.loot),
            };
            made = Some((written.clone(), with_xp));
            Some(written)
        });
        if listed {
            return None;
        }
        let (at, failed) = match result {
            Ok(wrote) => wrote,
            Err(refused) => {
                let why = match refused {
                    RewardsFault::Act(fault) => fault.words(),
                    RewardsFault::NotRead(why) => why,
                };
                report(draft, fault(why));
                return None;
            }
        };
        // The editor reports its own current save status, including after a retry.
        if !selected && let Some(why) = failed {
            if draft.is_waiting() {
                report(draft, fault(NOT_SAVED));
                return None;
            }
            report(draft, why);
        }
        let (written, with_xp) = made?;
        let byte = at + written.block.len() - 1;
        let has_xp = with_xp != Some(false);
        let ticket = self.marks.record_ticketed(RewardsMark(owner.clone()));
        self.done.insert(
            owner.clone(),
            RewardsDone {
                ticket,
                written,
                choice: match origin {
                    RewardFrom::Fight(_, true) => {
                        format!("{}.", crate::difficulty::xp_words(xp_sum))
                    }
                    RewardFrom::Fight(_, false) => "XP left out.".into(),
                    RewardFrom::Plan => rewards_choice(with_xp, xp_sum),
                },
                with_xp: has_xp,
                not_rolled: found.not_rolled,
                unknown: unknown * u64::from(has_xp),
                fight,
            },
        );
        matches!(origin, RewardFrom::Plan).then_some(byte)
    }
}

impl Sessions {
    /// The open journey's start on the clock, worked out again only when the Timeline changed
    /// or another journey opened.
    /// Also the open event's place in the list, for `checks::settle_length`.
    pub(super) fn journey_start(
        &mut self,
        book: &Book,
        open: Option<&str>,
    ) -> (Option<usize>, Option<u64>) {
        let Some(open) = open else {
            return (None, None);
        };
        if let Some((changes, id, at, start)) = &self.travel.start
            && *changes == book.changes()
            && id == open
        {
            return (*at, *start);
        }
        let at = book.events().iter().position(|event| event.id == open);
        let start = at
            .filter(|at| checks::shown(&book.events()[*at]))
            .and_then(|at| timeline::clock(book.events())[at]);
        self.travel.start = Some((book.changes(), open.to_owned(), at, start));
        (at, start)
    }

    /// The mark of the next occurrence of this encounter, read from the session note as the file
    /// holds it at this moment. `None` for a line with no mark, and for a note that cannot be
    /// read: then nothing is said about travel.
    pub fn road_mark(
        &self,
        session: Option<Uuid>,
        fight: &RoadFight,
        events: &[timeline::Event],
    ) -> Option<checks::RoadMark> {
        let note = self.notes.iter().find(|note| Some(note.id) == session)?;
        let text = std::fs::read_to_string(&note.path).ok()?;
        let target = Target::Fight(fight.targets.run_fight(fight.source, &fight.name)?);
        let (link, _, _) = plan_links(&text, events, session, &fight.targets, &fight.runs)
            .into_iter()
            .find(|(_, found, waiting)| *waiting && *found == target)?;
        checks::marked(&link.words).mark
    }

    /// F9, W5-D1, at `Begin combat`: where a fight that enters the Timeline now is played. One
    /// read of the files as they are on disk decides: `Timeline.md` gives the played fights,
    /// so the plan line this fight takes, and the journey and its check; the Timeline as Splat
    /// holds it must agree. `None` for a fight with no mark (an ordinary fight, no notice).
    pub fn road_at_begin(
        &self,
        book: &Book,
        session: Option<Uuid>,
        fight: &RoadFight,
    ) -> Option<Result<(checks::RoadMark, timeline::Within), checks::OffRoad>> {
        let disk = book.on_disk();
        // With `Timeline.md` not read, the plan line is the one the Timeline in memory gives.
        let mark = self.road_mark(session, fight, disk.as_deref().unwrap_or(book.events()))?;
        let placed = disk.ok_or(checks::OffRoad::NotRead).and_then(|disk| {
            mark.place(&disk, session)?;
            mark.place(book.events(), session)
        });
        Some(placed.map(|within| (mark, within)))
    }

    /// The fight just placed at `mark` is saved at once. After that save's merge with the file,
    /// the plan line it takes and its check are read again; when either is not the one the mark
    /// named, the fight goes after the session's last event, and the reason comes back.
    pub fn confirm_road(
        &self,
        book: &mut Book,
        session: Option<Uuid>,
        run: Uuid,
        fight: &RoadFight,
        mark: &checks::RoadMark,
    ) -> Option<checks::OffRoad> {
        book.save();
        let others: Vec<_> = book
            .events()
            .iter()
            .filter(|event| event.run != Some(run))
            .cloned()
            .collect();
        let why = match self.road_mark(session, fight, &others) {
            Some(read) if read == *mark => mark.place(book.events(), session).err(),
            _ => Some(checks::OffRoad::Changed),
        };
        if why.is_some() {
            book.leave_journey(run);
        }
        why
    }

    /// Take back the plan line of `Plan “…”` (`ticket`: the entry its line showed), while its
    /// owner holds and the note is as that act left it: through the session's own draft when one
    /// is open for it, else by the note's own checked path on its file (R26: it never selects
    /// that session or touches another draft). A refused Undo keeps the entry with its refusal
    /// (`Results::undo_or_refuse`): both readers' lines then open with it.
    pub fn undo_plan_line(&mut self, ticket: design::results::Ticket) {
        self.reconcile_plan_owners();
        let Some((note, path, refused)) = self.travel.planned.get_by(&ticket).map(|shown| {
            (
                shown.value().note,
                shown.value().path.clone(),
                shown.refusal().is_some(),
            )
        }) else {
            return;
        };
        // R45: once refused, the line's Undo is not offered again; a press that still reaches
        // it does nothing.
        if refused {
            return;
        }
        let draft = (self.selected == Some(note))
            .then_some(self.draft.as_mut())
            .flatten();
        let own_draft = draft.is_none();
        let root = self.campaign.as_ref().map(|campaign| campaign.path.clone());
        self.travel
            .planned
            .undo_or_refuse(ticket, |planned| {
                // A line whose own save failed and that a later save of its note wrote is taken
                // back from the file, by the checked path: the Undo holds that write's record.
                let undo = &planned.undo;
                let result = if let Some(draft) = draft {
                    // A draft that waits for a move or a choice refuses through `undo` itself. R45:
                    // when the draft holds the reversal and only its save failed, the note no longer
                    // holds the line, so the refusal ends at once (`follow_plan_line`, below); the
                    // failed save is the note's own fault, which its warning says.
                    undo.undo(draft)
                } else {
                    // R45: only the exact file the act recorded (its path, its session's id and the
                    // words the act left), through the note's checked path.
                    let other = crate::sessions::Draft::open_for(&planned.path, Some(planned.note));
                    match other.map(|other| other.in_campaign(root.as_deref())) {
                        Ok(mut other) => undo.undo(&mut other),
                        Err(error) => Err(ActFault::opening(&error)),
                    }
                };
                result.map_err(|fault| planned.refusal(&fault, planned.path.exists()))
            })
            .ok();
        self.travel.forget_look();
        if own_draft {
            // What the file holds now: a draft that could not save is dropped unpublished.
            self.read_note_again(note, &path);
        }
        self.follow_plan_line();
    }

    /// For tests: `look` at the newest plan line's entry in this campaign, of `note` when one is
    /// named.
    #[cfg(any(test, feature = "test-support"))]
    fn plan_entry<R>(
        &mut self,
        note: Option<Uuid>,
        look: impl FnOnce(design::results::Shown<'_, PlannedLine>) -> R,
    ) -> Option<R> {
        self.reconcile_plan_owners();
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        self.travel
            .planned
            .newest_first(&campaign)
            .find(|shown| note.is_none_or(|note| shown.value().note == note))
            .map(look)
    }

    /// A plan line's answer, for tests: the words the newest line (of `note`) opens with.
    #[cfg(any(test, feature = "test-support"))]
    pub fn plan_line_refusal_for(&mut self, note: Option<Uuid>) -> Option<String> {
        self.plan_entry(note, |shown| {
            shown.refusal().map(|refusal| refusal.words().to_string())
        })
        .flatten()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn plan_line_refusal(&mut self) -> Option<String> {
        self.plan_line_refusal_for(None)
    }

    /// The tone of a plan line's answer, for tests.
    #[cfg(test)]
    fn plan_line_tone(&mut self, note: Option<Uuid>) -> Option<Tone> {
        self.plan_entry(note, |shown| {
            shown.refusal().map(design::results::Refusal::tone)
        })
        .flatten()
    }

    /// Press the Undo of the newest plan line (of `note`), for tests, by the ticket of the
    /// entry its line shows; the refusal its line then opens with, if any.
    #[cfg(any(test, feature = "test-support"))]
    pub fn try_plan_undo_for(&mut self, note: Option<Uuid>) -> Option<String> {
        if let Some(ticket) = self.plan_entry(note, |shown| shown.ticket_for_caller_test()) {
            self.undo_plan_line(ticket);
        }
        self.plan_line_refusal_for(note)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn try_plan_undo(&mut self) -> Option<String> {
        self.try_plan_undo_for(None)
    }

    /// For tests: the fight of the newest plan line's result in this campaign.
    #[cfg(test)]
    fn planned_fight(&mut self) -> Option<String> {
        self.plan_entry(None, |shown| shown.value().chosen.name.clone())
    }

    /// Row 123, review 3, point 1: each plan line's result holds while its owner does: made in
    /// this campaign, for a session whose note is still in the folder at the file it wrote. Else
    /// the result ends here. A refused answer stays while its note is in the folder, wherever its
    /// file is (its Undo is never offered again, R45). It runs only when the campaign or the
    /// folder's listing changed (`notes_revision`), never on an unchanged frame.
    fn reconcile_plan_owners(&mut self) {
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        let key = (campaign, self.notes_revision);
        if self.travel.owners_seen == Some(key) {
            return;
        }
        self.travel.owners_seen = Some(key);
        if self.travel.planned.is_empty() {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        PLAN_OWNER_SCANS.with(|scans| scans.set(scans.get() + 1));
        let places = self.note_places().clone();
        let notes = &self.notes;
        self.travel.planned.end_unreachable(|planned| {
            planned.campaign == campaign && places.contains_key(&planned.note)
        });
        // R45: an Undo acts only on the file the act recorded. A result whose note is now at
        // another file ends; a refused answer is not ended by it.
        self.travel.planned.source_changed(|planned| {
            places
                .get(&planned.note)
                .is_none_or(|&at| notes[at].path == planned.path)
        });
        self.travel.forget_look();
    }

    /// Row 123, review 3, point 2: the draft open for `note`, found by its session, wherever its
    /// file is now.
    pub(super) fn session_draft(&mut self, note: Uuid) -> Option<&mut crate::sessions::Draft> {
        if self.selected == Some(note) {
            self.draft.as_mut()
        } else {
            None
        }
    }

    /// Row 123, review 3, point 3: read a note that no draft holds from its file again, for the
    /// offer, and in the folder's read for its links. Words a dropped draft held are never taken
    /// for saved ones.
    pub(super) fn read_note_again(&mut self, note: Uuid, path: &Path) {
        if self
            .gv_note_of(note)
            .is_some_and(|listed| listed.path == path)
        {
            self.read_file_again(path);
        } else {
            // A checked write can follow a rename before the next folder scan.
            self.refresh();
        }
        let body = std::fs::read_to_string(path)
            .ok()
            .map(|text| crate::sessions::body_of(&text).to_owned());
        self.see_words(note, path, body);
    }

    /// Row 123, point 2: where `note`'s words come from now. A note the open draft holds is the
    /// draft's; any other is read once at each disk check (`poll`, every `CHECK_DISK_EVERY`),
    /// and its generation changes only when its words do, whatever the file's time says.
    pub(super) fn note_source(&mut self, note: Uuid, path: &Path) -> NoteSource {
        if let Some(draft) = self.session_draft(note) {
            return NoteSource::Draft(draft.revision());
        }
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        let tick = self.last_check;
        let fresh = self.travel.watched.get(&note).is_some_and(|watched| {
            watched.campaign == campaign && watched.path == path && watched.tick == tick
        });
        if !fresh {
            let body = std::fs::read_to_string(path)
                .ok()
                .map(|text| crate::sessions::body_of(&text).to_owned());
            self.see_words(note, path, body);
        }
        if let Some(watched) = self.travel.watched.get_mut(&note) {
            watched.tick = tick;
            return NoteSource::Disk(watched.generation);
        }
        NoteSource::Disk(0)
    }

    pub(super) fn source_words(&self, note: Uuid, source: NoteSource) -> Option<&str> {
        match source {
            NoteSource::Draft(_) => self.draft.as_ref().map(|draft| draft.body.as_str()),
            NoteSource::Disk(_) => self
                .travel
                .watched
                .get(&note)
                .and_then(|watched| watched.body.as_deref()),
        }
    }

    fn see_words(&mut self, note: Uuid, path: &Path, body: Option<String>) {
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        let same = self.travel.watched.get(&note).is_some_and(|watched| {
            watched.campaign == campaign && watched.path == path && watched.body == body
        });
        if same {
            return;
        }
        self.travel.generation += 1;
        self.travel.forget_look();
        let tick = self.last_check;
        self.travel.watched.insert(
            note,
            Watched {
                campaign,
                path: path.to_owned(),
                body,
                generation: self.travel.generation,
                tick,
            },
        );
    }

    /// Final review point 2: whether `session`'s plan shows the plan line's result: only the
    /// plan of the note that holds the line, wherever its journey is now, while it holds.
    /// Whether the plan line's result still holds, for tests.
    #[cfg(test)]
    fn planned_live(&mut self) -> bool {
        self.follow_plan_line();
        self.plan_entry(None, |_| ()).is_some()
    }

    #[cfg(test)]
    fn plan_line_shown_in(&mut self, session: Option<Uuid>) -> bool {
        self.follow_plan_line();
        session.is_some_and(|note| self.plan_entry(Some(note), |_| ()).is_some())
    }

    /// Row 123, final review: the one place where the note's own events act on the plan line's
    /// result. `poll` calls it every frame on every page, so an edit, a save with other words, an
    /// outside change seen by the disk check, a discard or a move is met as it happens, with no
    /// view of the result drawn. At each change of the note's source (its draft's revision, or
    /// its disk generation), the Undo is live only when the note holds exactly the act's words,
    /// saved: the act's own write, or a later save of that same write. A result whose Undo is not
    /// live ends for good (reopening a view never brings it back), unless its Undo was refused:
    /// that answer stays, with its Undo waiting, until its own events end it (the refused
    /// attempt's life is not its Undo's). A quiet frame compares no words.
    pub(super) fn follow_plan_line(&mut self) {
        self.reconcile_plan_owners();
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        // Nothing to look at unless the store, the selection, the open draft's words or the disk
        // check changed since the last look: an unchanged frame walks no entry.
        let key = (
            campaign,
            self.selected,
            self.draft
                .as_ref()
                .map(|draft| (draft.revision(), draft.unsaved())),
            self.last_check,
        );
        if self.travel.followed == Some(key) {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        PLAN_FOLLOW_WALKS.with(|walks| walks.set(walks.get() + 1));
        // A refused answer is watched at its note's file now (R45: it stays through a move); a
        // result at the file its act recorded.
        if self.travel.planned.is_empty() {
            self.travel.followed = Some(key);
            return;
        }
        let places = self.note_places().clone();
        let notes = &self.notes;
        let held: Vec<(Uuid, std::path::PathBuf, NoteSource)> = self
            .travel
            .planned
            .newest_first(&campaign)
            .map(|shown| {
                let planned = shown.value();
                let path = if shown.refusal().is_some() {
                    places
                        .get(&planned.note)
                        .map_or_else(|| planned.path.clone(), |&at| notes[at].path.clone())
                } else {
                    planned.path.clone()
                };
                (planned.note, path, planned.seen)
            })
            .collect();
        let mut sources = std::collections::HashMap::with_capacity(held.len());
        let mut changed = false;
        for (note, path, seen) in held {
            let mut source = self.note_source(note, &path);
            // The draft that held the note closed: what its last save left is read from the
            // file now.
            if matches!((seen, source), (NoteSource::Draft(_), NoteSource::Disk(_))) {
                self.read_note_again(note, &path);
                source = self.note_source(note, &path);
            }
            changed |= source != seen;
            sources.entry(note).or_insert(source);
        }
        // Reading a note above can change a watched generation, which forgets the last look:
        // keep this look only now.
        self.travel.followed = Some(key);
        if !changed {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        timeline::page::PLAN_LINE_CHECKS.with(|checks| checks.set(checks.get() + 1));
        let selected = self.selected;
        let draft = self.draft.as_ref();
        let watched = &self.travel.watched;
        let source_of = |note: Uuid| sources.get(&note).copied();
        // The note's words as its source has them now: the selected draft's, or the file's.
        let body_of = |note: Uuid| match source_of(note) {
            Some(NoteSource::Draft(_)) => draft
                .filter(|_| selected == Some(note))
                .map(|draft| draft.body.as_str()),
            Some(NoteSource::Disk(_)) => watched
                .get(&note)
                .and_then(|watched| watched.body.as_deref()),
            None => None,
        };
        // R45: a refused answer ends when its note's words changed and no longer hold its line
        // (the DM removed it by hand, as the answer asks). Words that cannot be read end nothing.
        self.travel.planned.end_refusals(
            |planned| {
                source_of(planned.note) != Some(planned.seen)
                    && body_of(planned.note).is_some_and(|body| !body.contains(planned.line.trim()))
            },
            |_| false,
        );
        self.travel.planned.source_changed(|planned| {
            let Some(source) = source_of(planned.note) else {
                return true;
            };
            if source == planned.seen {
                return true;
            }
            let holds = match source {
                NoteSource::Draft(_) => draft.is_some_and(|draft| {
                    selected == Some(planned.note)
                        && !draft.has_unwritten_changes()
                        && planned.undo.live(draft)
                }),
                NoteSource::Disk(_) => watched
                    .get(&planned.note)
                    .is_some_and(|watched| watched.body.as_deref() == Some(planned.undo.after())),
            };
            planned.seen = source;
            holds
        });
    }

    /// Row 123: a refused plan Undo ends with the journey it was for. It reads the Timeline only
    /// when it changed (its revision), never on an unchanged frame.
    pub(super) fn end_plan_answers_of_lost_journeys(&mut self, book: &Book) {
        let revision = book.revision();
        if self.travel.journeys_seen == Some(revision) {
            return;
        }
        self.travel.journeys_seen = Some(revision);
        if self.travel.planned.is_empty() {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        PLAN_OWNER_SCANS.with(|scans| scans.set(scans.get() + 1));
        if self.travel.planned.end_refusals(
            |planned| book.position(&planned.journey).is_none(),
            // R45: a refused line's Undo never comes back; its result ends with its answer.
            |_| false,
        ) > 0
        {
            self.travel.forget_look();
        }
    }

    /// Row 123: an act on the plan line of `note` and `journey` ends that line's refused Undo,
    /// whatever the act does; another line's answer stays.
    fn end_plan_answer_of(&mut self, note: Uuid, journey: &str) {
        if self.travel.planned.end_refusals(
            |planned| planned.note == note && planned.journey == journey,
            // R45: a refused line's Undo never comes back; its result ends with its answer.
            |_| false,
        ) > 0
        {
            self.travel.forget_look();
        }
    }

    /// Row 123: Timeline's view of the plan of `journey`'s session, for its check results'
    /// offers. Read again only when the campaign, the session's note or its words, the Timeline
    /// or the read of the names changed. A journey with no session, or whose note is gone,
    /// offers nothing.
    pub fn journey_plan(
        &mut self,
        book: &Book,
        journey: &str,
        names: &PlanNames,
    ) -> Arc<JourneyPlan> {
        let session = book
            .events()
            .iter()
            .find(|event| event.id == journey)
            .and_then(|event| event.own_session());
        let Some((note, path)) = session.and_then(|id| {
            self.notes
                .iter()
                .find(|note| note.id == id)
                .map(|note| (note.id, note.path.clone()))
        }) else {
            return Arc::default();
        };
        let source = self.note_source(note, &path);
        let key = (
            self.campaign.as_ref().map(|campaign| campaign.id),
            note,
            path,
            source,
            book.changes(),
            names.revision,
            names.saved_runs_revision,
        );
        if let Some((known, plan)) = &self.travel.journey_plan
            && *known == key
        {
            return Arc::clone(plan);
        }
        let body = self.source_words(note, source);
        let plan = Arc::new(body.map_or_else(JourneyPlan::default, |body| {
            JourneyPlan::read(
                body,
                book.events(),
                Some(note),
                &names.targets,
                &names.saved_runs,
            )
        }));
        self.travel.journey_plan = Some((key, Arc::clone(&plan)));
        plan
    }

    /// Row 123, R26: `Plan “<name>”` pressed on Timeline. It never changes the Sessions page's
    /// selection, open draft, scene results or open event. The journey's session open there: the
    /// line goes through its draft, as the plan's own act. Another session: the act writes that
    /// note itself, through the note's checked path on a draft of its own, and its result and
    /// Undo stay bound to that note. The fault, when there is one, is for Timeline's block.
    pub fn plan_from_timeline(
        &mut self,
        book: &Book,
        journey: &str,
        chosen: &checks::Planned,
        names: &PlanNames,
    ) -> Result<(), String> {
        let session = book
            .events()
            .iter()
            .find(|event| event.id == journey)
            .and_then(|event| event.own_session());
        let Some((note, path, number)) = session.and_then(|id| {
            self.notes
                .iter()
                .find(|note| note.id == id)
                .map(|note| (note.id, note.path.clone(), note.number))
        }) else {
            return Err(format!("{NOT_ADDED} This journey’s session note is gone."));
        };
        // An act on this note's plan line for this journey ends that line's refused Undo,
        // whatever it does; another line's answer stays.
        self.end_plan_answer_of(note, journey);
        // The session's own draft, found by its session wherever its file went: it writes,
        // unless it waits for a move or a choice; then nothing else writes the note.
        if let Some(draft) = self.session_draft(note) {
            if draft.path != path || draft.needs_attention() {
                return Err(format!(
                    "{NOT_ADDED} Session {number}’s note needs a choice first. Open it in Sessions."
                ));
            }
            return self
                .plan_line_act(
                    book,
                    Some(note),
                    journey,
                    chosen,
                    &names.targets,
                    &names.saved_runs,
                )
                .map_err(|words| format!("{NOT_ADDED} {words}"));
        }
        let mut other = crate::sessions::Draft::open_for(&path, Some(note))
            .map(|other| other.in_campaign(self.campaign_root().as_deref()))
            .map_err(|error| format!("{NOT_ADDED} {}", ActFault::opening(&error).words()))?;
        let written = write_plan_line(
            &mut other,
            note,
            book,
            journey,
            chosen,
            &names.targets,
            &names.saved_runs,
        );
        // What the file holds now; the one-act draft is dropped, saved or not.
        self.read_note_again(note, &path);
        match written {
            Written::Already => Ok(()),
            Written::Done(Ok(undo)) => {
                self.keep_plan_line(book, journey, chosen, note, path, undo);
                Ok(())
            }
            // A draft of its own that could not save holds nothing for an Undo.
            Written::Done(Err(fault)) => Err(format!("{NOT_ADDED} {}", fault.words())),
        }
    }

    /// Row 123: each `Plan “<name>”`'s result and `Undo add plan line` as footer lines of this
    /// frame, from the one store both readers read (`Travel::planned`): the Session plan shows
    /// the lines of the note it shows (`in_session`), Timeline's list every line of the campaign
    /// (`None`). While a line's Undo is refused, it opens with the refusal, in the tone of its
    /// cause, and its Undo shows only while the note is as the act left it. Two lines tell their
    /// Undos apart by their fights.
    fn plan_line_kept<'f, A: Clone>(
        &mut self,
        frame: &'f PaneFrame,
        live: &PaneFrame,
        in_session: Option<Option<Uuid>>,
        undo: A,
    ) -> Vec<KeptLine<'f, A>> {
        self.follow_plan_line();
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        let planned = &self.travel.planned;
        let rows = self
            .travel
            .footer
            .get(planned.revision(), (campaign, in_session), || {
                let mut rows = PlanRows::default();
                for (at, shown) in planned.positions(&campaign) {
                    if in_session.is_none_or(|session| session == Some(shown.value().note)) {
                        if shown.refusal().is_some() {
                            rows.refused.push(at);
                        } else {
                            rows.live.push(at);
                        }
                    }
                }
                rows
            });
        let several = rows.live.len() + rows.refused.len() > 1;
        planned
            .visible(live, &rows.live)
            .chain(planned.visible(frame, &rows.refused))
            .map(|shown| {
                // R45: a refused line offers no Undo again.
                let refused = shown.refusal().is_some();
                let apart = several
                    .then(|| shown.value().apart.as_deref())
                    .flatten()
                    .and_then(design::results::Name::new);
                shown.outcome_told_apart(frame, apart.as_ref(), |planned| {
                    let (words, step) = plan_line_words(planned, several);
                    let said = Said::new(words);
                    if refused {
                        said.into()
                    } else {
                        said.undo(step.pressed_as(undo.clone())).into()
                    }
                })
            })
            .collect()
    }

    /// Timeline's footer lines of the plan lines' results (`plan_line_kept`).
    pub fn plan_line_lines<'f, A: Clone>(
        &mut self,
        frame: &'f PaneFrame,
        live: &PaneFrame,
        undo: A,
    ) -> Vec<KeptLine<'f, A>> {
        self.plan_line_kept(frame, live, None, undo)
    }

    /// A plan line written: its result, with its order and its Undo, which replaces an earlier
    /// one of the same note and journey. The session's label is taken now, for its answers, and
    /// what tells it apart from a line that reads alike (the same fight in a session of the same
    /// label): its journey's label, then a number past the others' (`PlannedLine::apart`). It is
    /// made here, once, from the other entries, never from a line's place in a list.
    fn keep_plan_line(
        &mut self,
        book: &Book,
        journey: &str,
        chosen: &checks::Planned,
        note: Uuid,
        path: std::path::PathBuf,
        undo: NoteUndo,
    ) {
        let journey_label = journey_label(book, journey);
        let line = road_plan_line(book, journey, chosen);
        let seen = self.note_source(note, &path);
        let session = self
            .notes
            .iter()
            .find(|known| known.id == note)
            .map(crate::sessions::Note::label)
            .unwrap_or_default();
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        let alike: Vec<(&str, u32, Option<&str>)> = self
            .travel
            .planned
            .newest_first(&campaign)
            .map(|shown| shown.value())
            .filter(|other| {
                !(other.note == note && other.journey == journey)
                    && other.chosen.name == chosen.name
                    && other.session == session
            })
            .map(|other| {
                (
                    other.journey_label.as_str(),
                    other.ordinal,
                    other.apart.as_deref(),
                )
            })
            .collect();
        let (apart, ordinal) = told_apart(&journey_label, &alike);
        self.travel.forget_look();
        self.travel.planned.record(PlannedLine {
            seen,
            campaign,
            journey: journey.to_owned(),
            chosen: chosen.clone(),
            note,
            session,
            apart,
            ordinal,
            journey_label,
            line,
            path,
            undo,
        });
    }

    /// `Plan “<name>”`: write its line into the selected session's note, before the first fight
    /// still to come. A fight already to come there, in the words as they are now, writes nothing
    /// and keeps the earlier Undo. The result and its Undo go to `Travel::planned`; the fault
    /// comes back.
    fn plan_line_act(
        &mut self,
        book: &Book,
        session: Option<Uuid>,
        journey: &str,
        chosen: &checks::Planned,
        targets: &Arc<Targets>,
        runs: &SavedRuns,
    ) -> Result<(), String> {
        let (Some(draft), Some(note)) = (&mut self.draft, session) else {
            return Ok(());
        };
        let path = draft.path.clone();
        let written = write_plan_line(draft, note, book, journey, chosen, targets, runs);
        match written {
            Written::Already => Ok(()),
            Written::Done(Ok(undo)) => {
                self.keep_plan_line(book, journey, chosen, note, path, undo);
                Ok(())
            }
            Written::Done(Err(fault)) => {
                let words = fault.words().to_owned();
                if let ActFault::NotSaved(_, undo) = fault {
                    self.keep_plan_line(book, journey, chosen, note, path, undo);
                }
                Err(words)
            }
        }
    }

    /// Carry out an act on a journey's checks. `Plan` writes the session note; the others write
    /// `Timeline.md`.
    pub(super) fn travel_act(
        &mut self,
        book: &mut Book,
        session: Option<Uuid>,
        id: &str,
        act: checks::Act,
        plan: &Plan<'_>,
    ) {
        self.travel.block.clear_problem();
        if act == checks::Act::Start {
            // The row opens on its checks, with focus where the length goes.
            self.open_event = Some(id.to_owned());
            self.reveal_event = true;
            self.travel.focus_length = book
                .events()
                .iter()
                .any(|event| event.id == id && event.duration.trim().is_empty());
        }
        if let checks::Act::Plan(chosen) = &act {
            // An act on this note's plan line for this journey ends that line's refused Undo,
            // whatever it does; another line's answer stays.
            if let Some(note) = session {
                self.end_plan_answer_of(note, id);
            }
            if let Err(words) =
                self.plan_line_act(book, session, id, chosen, &plan.targets, plan.saved_runs)
            {
                self.travel.block.failed(&act, words);
            }
            return;
        }
        if let Err(error) = checks::apply(book, id, &act, plan.tables) {
            self.travel.block.failed(&act, error);
        }
    }

    /// The selected session's ID: where an encounter editor opened from the plan goes back to.
    pub fn selected_id(&self) -> Option<Uuid> {
        self.selected
    }

    /// The plan that asked for a run shows why it could not open.
    pub fn plan_fight_answer(&mut self, why: Option<String>) {
        self.scenes.refused_fight = why;
    }

    /// A planned fight's `Edit encounter` that opened nothing: why, on the page where the DM acted.
    pub fn encounter_not_opened(&mut self, why: String) {
        self.say(Tone::Warning, why, None);
    }

    /// Editing a note ends only that note's result. An unchanged redraw reads no words.
    pub(super) fn follow_note_change(&mut self) {
        if self.note_changes.is_empty() {
            return;
        }
        let owner = self.of_session(self.selected);
        let (Some(store), Some(draft)) = (self.note_changes.get_mut(&owner), &self.draft) else {
            return;
        };
        let Some(shown) = store.get(&owner) else {
            return;
        };
        if shown.value().revision != draft.revision() {
            store.source_changed(|removed| {
                removed.revision = draft.revision();
                removed.undo.live(draft)
                    && removed.undo.write_in(draft).is_ok_and(|write| {
                        write.is_none_or(|write| draft.file_text() == Some(write.written()))
                    })
            });
            if store.is_empty() {
                self.note_changes.remove(&owner);
            }
        }
    }

    /// Undo only the result that was shown and only in its own session.
    pub(super) fn undo_note_change(&mut self, ticket: design::results::Ticket) {
        let owner = self.of_session(self.selected);
        let (Some(store), Some(draft)) = (self.note_changes.get_mut(&owner), &mut self.draft)
        else {
            return;
        };
        match store.undo_by(ticket, |removed| match removed.undo.undo(draft) {
            Ok(()) | Err(ActFault::NotSaved(..)) => Ok(()),
            Err(fault) => Err((removed.edit, removed.name.clone(), Box::new(fault))),
        }) {
            Ok(_) => {
                self.note_changes.remove(&owner);
            }
            Err(design::results::ByTicket::Failed((edit, name, fault))) => {
                if matches!(edit, kept::LinkEdit::Remove) {
                    self.link_fault(&name, *fault, true);
                } else {
                    self.say(
                        Tone::Warning,
                        format!("Could not undo adding “{name}”. {}", fault.words()),
                        self.selected,
                    );
                }
            }
            Err(design::results::ByTicket::Gone) => {}
        }
    }

    pub(super) fn note_change_message<'f>(
        &mut self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::SessionAct>,
    ) {
        self.follow_note_change();
        let owner = self.of_session(self.selected);
        if let Some(shown) = self
            .note_changes
            .get(&owner)
            .and_then(|store| store.get(&owner))
        {
            messages.kept(shown.outcome(frame, |removed| {
                let (verb, words) = match removed.edit {
                    kept::LinkEdit::Remove => (
                        Verb::Remove,
                        crate::sentence!("Removed “{}” from the plan.", removed.name),
                    ),
                    kept::LinkEdit::Plan => (
                        Verb::Add,
                        crate::sentence!("Added “{}” to the plan.", removed.name),
                    ),
                    kept::LinkEdit::Notes => (
                        Verb::Add,
                        crate::sentence!("Added “{}” to the notes.", removed.name),
                    ),
                };
                Said::new(words)
                    .undo(
                        UndoStep::of(verb, removed.name.as_str())
                            .pressed_as(pressed(FooterAct::UndoNoteChange)),
                    )
                    .into()
            }));
        }
    }

    /// The owner of the plan's result of `kind` in this campaign's session folder.
    fn plan_owner(folder: Option<&std::path::Path>, kind: PlanKind) -> kept::PlanOwner {
        kept::PlanOwner {
            root: folder.map(std::path::Path::to_path_buf).unwrap_or_default(),
            kind,
        }
    }

    /// A plan result was just done, with its data: the plan's store issues its order now, and
    /// it replaces the last result of its kind.
    fn mark_plan(
        marks: &mut design::Results<kept::PlanOwner, kept::PlanMark>,
        folder: Option<&std::path::Path>,
        held: Held,
    ) {
        marks.record(kept::PlanMark {
            root: folder.map(std::path::Path::to_path_buf).unwrap_or_default(),
            held,
        });
    }

    /// The data of this campaign's plan result of `kind`, while it stands.
    pub(super) fn plan_mark(&self, kind: PlanKind) -> Option<&Held> {
        let owner = Self::plan_owner(self.folder.as_deref(), kind);
        self.plan_marks.get(&owner).map(|shown| &shown.value().held)
    }

    /// The plan result of `kind` ends, with its data (the note's next edit, another session).
    pub(super) fn end_plan_mark(&mut self, kind: PlanKind) {
        let owner = Self::plan_owner(self.folder.as_deref(), kind);
        self.plan_marks.owner_changed(&owner);
    }

    /// A scene act's Undo ends for good at another change of the note's words or in another
    /// note, also when the words come back to what the act left.
    pub(super) fn end_scene_marks(&mut self) {
        let draft = self.draft.as_ref();
        self.plan_marks.end_unreachable(|mark| {
            mark.held
                .scene_undo()
                .is_none_or(|undo| draft.is_some_and(|draft| undo.live(draft)))
        });
    }

    /// The note moved to a new file, and the scene acts' Undos follow it.
    pub(super) fn scene_marks_moved(&mut self, from: &std::path::Path, to: &std::path::Path) {
        self.plan_marks.source_changed(|mark| {
            match &mut mark.held {
                Held::SceneAdded { undo, .. } | Held::SceneRemoved { undo, .. } => {
                    undo.moved(from, to);
                }
                Held::DeletedRun { .. } => {}
            }
            true
        });
    }

    /// This frame's footer line of the plan's result of `kind`, made from its data by `make`,
    /// with the order its act's store issued and that entry's ticket.
    fn plan_line<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::SessionAct>,
        kind: PlanKind,
        make: impl FnOnce() -> KeptOutcome<super::SessionAct>,
    ) {
        let owner = Self::plan_owner(self.folder.as_deref(), kind);
        if let Some(shown) = self.plan_marks.get(&owner) {
            messages.kept(shown.outcome(frame, |_| make()));
        }
    }

    /// The Undo of the plan's result its footer line's `ticket` names, by `undo` with its data,
    /// which says whether it was done; the result then ends, and its data comes back. A result
    /// replaced or ended since is gone, and nothing runs.
    fn undo_plan_mark(
        &mut self,
        ticket: Option<design::results::Ticket>,
        undo: impl FnOnce(&mut Self, &Held) -> bool,
    ) -> Option<Held> {
        let ticket = ticket?;
        let mut marks = std::mem::take(&mut self.plan_marks);
        let done = marks
            .undo_by(ticket, |mark| {
                if undo(self, &mark.held) {
                    Ok(())
                } else {
                    Err(())
                }
            })
            .ok();
        self.plan_marks = marks;
        done.map(|(mark, ())| mark.held)
    }

    /// An event the plan's Add strip just added: its title is its kind's word, and its result
    /// (`timeline::Added`, the event's own, in the book) keeps its Undo (both UIs).
    pub(super) fn record_plan_add(&mut self, id: &str, book: &mut Book) {
        if let Some(event) = book.events_mut().iter_mut().find(|event| event.id == *id) {
            event.title = event.kind.word().to_owned();
        }
        book.record_added(id);
        self.open_event = None;
    }

    /// A press in the plan's footer. Returns the rewards' act (with the press's ticket), which
    /// the caller does after the rows (both UIs).
    pub(super) fn plan_footer_press(
        &mut self,
        press: design::outcome::Press<super::SessionAct>,
        book: &mut Book,
        plan: &Plan<'_>,
    ) -> Option<(RewardsAct, Option<design::results::Ticket>)> {
        let session = self.selected;
        let mut rewards = None;
        match press.id {
            super::SessionAct::Plan(act) => match act {
                FooterAct::GoToGroup => self.show_group_plan(),
                FooterAct::GoToEncounters => {
                    self.wants_encounters = self.scenes.refused_fight.take().is_some();
                }
                FooterAct::DismissFight => self.scenes.refused_fight = None,
                FooterAct::UndoGroupDiscard => self.wants_group_undo = press.ticket,
                FooterAct::UndoNoteChange => {
                    if let Some(ticket) = press.ticket {
                        self.undo_note_change(ticket);
                    }
                }
                FooterAct::UndoDeletedRun => {
                    self.undo_plan_mark(press.ticket, Self::undo_deleted_run);
                }
                FooterAct::UndoAdd => {
                    if let Some(ticket) = press.ticket {
                        book.undo_added(&ticket);
                    }
                }
                FooterAct::UndoRemove => {
                    if let Some(ticket) = press.ticket {
                        book.undo_remove(ticket);
                        self.removed_event_in_plan = false;
                        self.plan_notice_state = None;
                    }
                }
                FooterAct::UndoRuling => {
                    if let Some(ticket) = press.ticket {
                        book.undo_restores(ticket);
                    }
                }
                // A scene's footer Undo reaches only the result its line showed; the result
                // ends, and its data goes to the Undo, whatever its save does.
                FooterAct::UndoScene => {
                    if let Some(held) = self.undo_plan_mark(press.ticket, |_, _| true) {
                        self.undo_scene(held, session);
                    }
                }
                FooterAct::Rewards(act) => rewards = Some((act, press.ticket)),
                FooterAct::UndoPlanLine => {
                    if let Some(ticket) = press.ticket {
                        self.undo_plan_line(ticket);
                    }
                }
                FooterAct::File(act) => file_act(book, act, press.ticket),
                FooterAct::UndoMove => {
                    if let Some(ticket) = press.ticket {
                        self.undo_plan_move(book, ticket);
                    }
                }
            },
            _ => self.gv_session_press(press, book, plan),
        }
        rewards
    }

    /// `Remove from plan` of a fight takes this occurrence, even when two rows
    /// name the same encounter.
    pub(super) fn remove_planned_fight(
        &mut self,
        (position, name): (usize, String),
        planned: &[Planned],
    ) {
        let Some(link) = planned.get(position).and_then(|row| row.link.as_ref()) else {
            return;
        };
        self.remove_plan_link(name, link);
    }

    /// A group can also be linked elsewhere in the note. Take only its plan link.
    pub(super) fn remove_planned_group(&mut self, name: String, row: &Planned, targets: &Targets) {
        let Some(draft) = &self.draft else {
            return;
        };
        let Some(link) = group_link(draft.body.as_str(), targets, &row.found) else {
            self.say(
                Tone::Warning,
                format!("{name} has no link in the plan. Check the rest of the note."),
                self.selected,
            );
            return;
        };
        self.remove_plan_link(name, &link);
    }

    /// Save typing first. The act's Undo then restores just this link, including its
    /// original spelling and any Markdown around it.
    fn remove_plan_link(&mut self, name: String, link: &crate::sessions::PlanLink) {
        let (Some(note), Some(draft)) = (self.selected, &mut self.draft) else {
            return;
        };
        let result = draft.apply(note, Apply::Now, |words| {
            link.stands_in(words).then(|| unlink(words, link))
        });
        match result {
            Ok(undo) | Err(ActFault::NotSaved(_, undo)) => {
                self.keep_link_edit(kept::LinkEdit::Remove, name, undo);
            }
            Err(fault) => self.link_fault(&name, fault, false),
        }
    }

    pub(super) fn keep_link_edit(
        &mut self,
        edit: kept::LinkEdit,
        name: String,
        undo: crate::sessions::NoteUndo,
    ) {
        let session = self.of_session(self.selected);
        let Some(draft) = &self.draft else { return };
        self.note_changes
            .entry(session.clone())
            .or_default()
            .record(kept::NoteChange {
                session,
                edit,
                name,
                undo,
                revision: draft.revision(),
            });
    }

    pub(super) fn link_fault(&mut self, name: &str, fault: ActFault, undo: bool) {
        use design::results::{FailedAct, Fallback, Kind, Name, Thing};
        if !undo && fault == ActFault::LineChanged {
            self.say(
                Tone::Warning,
                format!("{name} was not removed: its plan line changed. Try again."),
                self.selected,
            );
            return;
        }
        let (Some(note), Some(draft)) = (self.selected, &self.draft) else {
            return;
        };
        let within = self.scene_within(note);
        let what = Thing::new(
            Kind::PlanLine,
            Name::new(name).unwrap_or(Name::fallback(Fallback::ThisFight)),
        );
        let failed = if undo {
            FailedAct::NotPutBack { what, into: within }
        } else {
            FailedAct::NotRemoved { what, from: within }
        };
        self.scenes.fault = Some(scene_fault(draft, fault, (failed, undo)));
    }

    /// The rewards' act, as the rows or the footer gave it (both UIs).
    pub(super) fn do_rewards_act(
        &mut self,
        (act, ticket): (RewardsAct, Option<design::results::Ticket>),
        book: &mut Book,
        plan: &Plan<'_>,
    ) {
        let Some(note) = self.selected else { return };
        match (act, ticket) {
            (RewardsAct::Undo(event), Some(ticket)) => {
                self.undo_rewards(ticket, &RewardsOwner { note, event })
            }
            (RewardsAct::Undo(_), None) => {}
            (RewardsAct::Add(event, run), _) => self.add_fight_rewards(
                &RewardsOwner { note, event },
                run,
                book,
                plan.run_directory.as_deref(),
                RewardFrom::Plan,
            ),
        }
    }

    /// A planned event's `Remove` (both UIs).
    pub(super) fn remove_plan_event(&mut self, id: &str, book: &mut Book) {
        book.remove(id);
        self.removed_event_in_plan = true;
        self.witness_plan_results_now(book);
        self.open_event = None;
    }

    /// A saved run's `Delete the saved run` (both UIs).
    pub(super) fn delete_plan_run(
        &mut self,
        saved: &crate::encounter_run::SavedRunInfo,
        book: &Book,
    ) {
        match crate::encounter_run::DeletedRun::delete(saved) {
            Ok(deleted) => {
                self.witness_plan_results_now(book);
                self.record_deleted_run(book, deleted, saved.id);
            }
            Err(error) => self.rename_problem = Some(error),
        }
    }

    /// An event row's title: open it in place, or close it (both UIs).
    pub(super) fn toggle_plan_event(&mut self, id: String) {
        self.fight = None;
        self.show_fight_log = false;
        self.reveal_event = true;
        self.open_event = (self.open_event.as_ref() != Some(&id)).then_some(id);
    }

    pub(super) fn plan_footer_messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        book: &mut Book,
        plan: &Plan<'_>,
        shown: Shown,
        planned_results: &[(String, bool)],
    ) -> Messages<'f, super::SessionAct> {
        let session = self.selected;
        let here = self.group_session == session;
        let mut messages = Messages::new();
        if let Some(why) = &self.scenes.refused_fight {
            messages.outcome(
                FaultMessage::new(&PlanFault::Check(as_sentence(why)))
                    .choice(Choice::new(
                        MessageChoice::Choice("Open Encounters"),
                        pressed(FooterAct::GoToEncounters),
                    ))
                    .choice(Choice::new(
                        MessageChoice::Dismiss(design::outcome::Lost::Nothing),
                        pressed(FooterAct::DismissFight),
                    )),
            );
        }
        if plan.group_open && self.not_being_played().is_none() {
            let label = self
                .group_session
                .and_then(|id| self.gv_note_of(id))
                .map_or_else(
                    || "another session".to_owned(),
                    |note| format!("“{}”", note.label()),
                );
            messages.outcome(
                Notice::new(crate::sentence!(
                    "A group is being assembled in the plan of {}.",
                    label
                ))
                .choice(Choice::new(
                    MessageChoice::Choice("Open in Session"),
                    pressed(FooterAct::GoToGroup),
                )),
            );
        }
        // M0244: the Encounters store's own line of the discard, with its order and ticket.
        if here && let Some(line) = (plan.group_discard)(frame) {
            messages.kept(line.map(|()| pressed(FooterAct::UndoGroupDiscard)));
        }
        if let Some(problem) = &self.rename_problem {
            messages.outcome(Outcome::Refused(as_sentence(problem)));
        }
        file_messages(frame, &mut messages, book, |act| {
            pressed(FooterAct::File(act))
        });
        self.plan_messages(frame, &mut messages, book, session, plan, planned_results);
        self.scene_messages(frame, &mut messages, shown);
        self.moved_lines(book, frame, &mut messages, pressed(FooterAct::UndoMove));
        self.note_change_message(frame, &mut messages);
        // Round 27 FN1, FK3, SK2: rewards results and their fault are the footer's, by fight.
        self.rewards.see(self.draft.as_ref(), session, book);
        if let Some(note) = session {
            let revision = self.draft.as_ref().map(|draft| draft.revision());
            self.rewards.in_footer(frame, &mut messages, note, revision);
        }
        // Round 27 FE7: `Plan “<name>”`'s result and `Undo plan line`, in the plan of its
        // journey's session, while the note is as the act left it; a refused Undo's answer,
        // until its own events end it. The same stored line as Timeline's footer.
        for line in self.plan_line_kept(
            frame,
            frame,
            Some(session),
            pressed(FooterAct::UndoPlanLine),
        ) {
            messages.kept(line);
        }
        messages
    }

    /// While the DM types a scene, the fold holds.
    fn fold_holds(&self) -> bool {
        self.scenes.typing
            || self
                .scene_drafts
                .open
                .as_ref()
                .is_some_and(|(_, field)| field.focus)
    }

    /// The scenes' fold for the plan view: whether they fold now,
    /// and whether the heading offers `N scenes`.
    pub(super) fn scene_fold(&mut self, count: usize) -> (bool, bool) {
        let hold = self.fold_holds();
        self.scenes.fold.state(count, hold)
    }

    /// `N scenes` pressed while the scenes were `folded`: they open in place, or close again.
    pub(super) fn press_scene_fold(&mut self, folded: bool) {
        self.scenes.fold.open = Some(folded);
    }

    /// Folded scenes keep their most recent height until they are shown again.
    pub(super) fn note_fold_measure(
        &mut self,
        folded: bool,
        viewport: f32,
        closed: f32,
        scenes: f32,
    ) -> bool {
        let hold = self.fold_holds();
        let fold = &mut self.scenes.fold;
        fold.viewport = Some(viewport);
        fold.closed = closed;
        if !folded {
            fold.scenes = scenes;
        }
        !hold && fold.measured() != fold.overflow
    }

    pub(super) fn plan_projection(
        &mut self,
        book: &Book,
        session: Option<Uuid>,
        plan: &Plan<'_>,
        index: Option<&ContentIndex>,
    ) -> Arc<PlanProjection> {
        let note = selected_words(self.draft.as_ref(), session);
        self.plan_projection
            .project(&mut self.plan_model, &note, book, plan, index)
    }

    pub(super) fn plan_model(
        &mut self,
        index: Option<&ContentIndex>,
        plan: &Plan<'_>,
    ) -> Arc<PlanModel> {
        let note = selected_words(self.draft.as_ref(), self.selected);
        self.plan_model.model(&note, index, plan)
    }

    /// The scenes' results shown in the plan's message footer (`Shown`). The Undo stays the
    /// note's, so it stays in reach.
    fn scene_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::SessionAct>,
        shown: Shown,
    ) {
        if let Some(fault) = &self.scenes.fault
            && shown.fault == Some(Place::Footer)
        {
            messages.outcome(FaultMessage::new(&fault.what));
        }
        if shown.added == Some(Place::Footer)
            && let Some(Held::SceneAdded {
                undo,
                words,
                from_field,
            }) = self.plan_mark(PlanKind::SceneAdded)
            && self.draft.as_ref().is_some_and(|draft| undo.live(draft))
        {
            self.plan_line(frame, messages, PlanKind::SceneAdded, || {
                let (message, kind) = if *from_field {
                    (crate::sentence!("Scene added."), "scene")
                } else {
                    (crate::sentence!("Reminder added."), "reminder")
                };
                // A reminder and the Timeline event can both be called “Long rest”.
                Said::new(message)
                    .undo(
                        UndoStep::of(Verb::Add, format!("{kind} “{words}”"))
                            .pressed_as(pressed(FooterAct::UndoScene)),
                    )
                    .into()
            });
        }
        if shown.removed == Some(Place::Footer)
            && let Some(Held::SceneRemoved { words, undo }) = self.plan_mark(PlanKind::SceneRemoved)
            && self.draft.as_ref().is_some_and(|draft| undo.live(draft))
        {
            self.plan_line(frame, messages, PlanKind::SceneRemoved, || {
                Said::new(crate::sentence!("Removed “{}” from the plan.", words))
                    .undo(
                        UndoStep::of(Verb::Remove, words.as_str())
                            .pressed_as(pressed(FooterAct::UndoScene)),
                    )
                    .into()
            });
        }
    }

    /// The session as a refusal names it.
    fn scene_within(&self, note: Uuid) -> design::results::Name {
        self.notes
            .iter()
            .find(|one| one.id == note)
            .map(crate::sessions::Note::label)
            .and_then(design::results::Name::new)
            .unwrap_or(design::results::Name::fallback(
                design::results::Fallback::ThatSession,
            ))
    }

    /// Taking a party rest completes one matching reminder in the open plan. It is an
    /// ordinary checkbox edit, so the editor can undo it separately from the Timeline event.
    pub fn complete_rest(&mut self, session: Uuid, rest: &str) {
        if self.selected != Some(session) {
            return;
        }
        let Some(draft) = &self.draft else { return };
        let task = crate::sessions::plan_lines(&draft.body)
            .into_iter()
            .find_map(|line| match line {
                PlanLine::Task(task) if !task.done && task.words == rest => Some(task),
                _ => None,
            });
        if let Some(task) = task {
            self.scene_act(SceneAct::Tick(task), Some(session));
        }
    }

    /// One scene act, through the note's one act path: it follows the disk, changes the one line
    /// that the row was drawn from and saves at once. What it could not do shows where the DM
    /// acted. An act whose save failed keeps its Undo: the fragment waits in the draft.
    pub(super) fn scene_act(&mut self, act: SceneAct, session: Option<Uuid>) {
        if let SceneAct::StartFight(fight) = act {
            self.wants_start_fight = Some(fight);
            return;
        }
        if let SceneAct::AddToLog(entry, name, words) = act {
            self.wants_log = Some(super::SceneLog {
                entry,
                name,
                words,
                session: session.and_then(|id| {
                    Some(crate::world::SceneSession {
                        id,
                        link: self.link_to(id)?,
                    })
                }),
            });
            return;
        }
        let Some(note) = session else {
            return;
        };
        let within = self.scene_within(note);
        let Some(draft) = &mut self.draft else {
            return;
        };
        let scenes = &mut self.scenes;
        let (marks, folder) = (&mut self.plan_marks, self.folder.as_deref());
        scenes.fault = None;
        use design::results::FailedAct;
        let from_field = matches!(act, SceneAct::Add(_));
        let (result, failed) = match act {
            SceneAct::StartFight(_) | SceneAct::AddToLog(..) => return,
            SceneAct::Add(words) | SceneAct::Reminder(words) => {
                let mut not_shown = None;
                let result = draft.apply(note, Apply::Now, |text| {
                    add_scene(text, &words)
                        .map_err(|why| not_shown = Some(why))
                        .ok()
                });
                let result = crate::sessions::with_shown(result, not_shown);
                let words = plain_links(&words);
                let failed = FailedAct::NotAdded {
                    what: scene_thing(&words),
                    to: within,
                };
                if let Ok(undo) | Err(ActFault::NotSaved(_, undo)) = &result {
                    let undo = undo.clone();
                    Self::mark_plan(
                        marks,
                        folder,
                        Held::SceneAdded {
                            undo,
                            words,
                            from_field,
                        },
                    );
                    scenes.reveal_added = Some(draft.revision());
                    if scenes.fold.overflow || scenes.fold.open == Some(false) {
                        scenes.fold.open = Some(true);
                    }
                    if from_field && let Some((owner, field)) = &mut self.scene_drafts.open {
                        *owner = design::memo::Revised::new(note);
                        field.clear();
                        field.focus = true;
                    }
                }
                (result.map(drop), (failed, false))
            }
            SceneAct::Tick(task) => {
                let what = scene_thing(&plain_links(&task.words));
                let failed = if task.done {
                    FailedAct::NotUnticked { what, within }
                } else {
                    FailedAct::NotTicked { what, within }
                };
                // A tick has no result line and no Undo of its own: the note's own write.
                let result = draft.apply_own(note, Apply::Now, |text| {
                    change_line(
                        text,
                        task.at,
                        &task.line,
                        Some(&ticked(&task.line, !task.done)),
                    )
                });
                (result, (failed, false))
            }
            SceneAct::Remove(task) => {
                let result = draft.apply(note, Apply::Now, |text| {
                    change_line(text, task.at, &task.line, None)
                });
                let words = plain_links(&task.words);
                let failed = FailedAct::NotRemoved {
                    what: scene_thing(&words),
                    from: within,
                };
                if let Ok(undo) | Err(ActFault::NotSaved(_, undo)) = &result {
                    let undo = undo.clone();
                    Self::mark_plan(marks, folder, Held::SceneRemoved { words, undo });
                }
                (result.map(drop), (failed, false))
            }
        };
        scenes.fault = result.err().map(|fault| scene_fault(draft, fault, failed));
    }

    /// The Undo of a scene act, with the data its result held (its footer's press took it from
    /// the plan's store): the scene goes back out of the note, or back in.
    fn undo_scene(&mut self, held: Held, session: Option<Uuid>) {
        let Some(note) = session else {
            return;
        };
        let within = self.scene_within(note);
        let Some(draft) = &mut self.draft else {
            return;
        };
        use design::results::FailedAct;
        let (undo, failed) = match held {
            Held::SceneAdded { undo, words, .. } => (
                undo,
                FailedAct::NotRemoved {
                    what: scene_thing(&words),
                    from: within,
                },
            ),
            Held::SceneRemoved { words, undo } => (
                undo,
                FailedAct::NotPutBack {
                    what: scene_thing(&words),
                    into: within,
                },
            ),
            Held::DeletedRun { .. } => return,
        };
        self.scenes.fault = undo
            .undo(draft)
            .err()
            .map(|fault| scene_fault(draft, fault, (failed, true)));
    }

    /// The plan's results were just issued, over the note's words `after` and the events now,
    /// in the session folder open now: their next edit ends them (`end_plan_results_after_edits`).
    fn witness_plan_results(&mut self, after: String, book: &Book) {
        self.plan_notice_state = Some(PlanWitness {
            root: self.folder.clone().unwrap_or_default(),
            body: after,
            events: book.events().to_vec(),
        });
    }

    /// `witness_plan_results` over the open note's words as they are now.
    pub(super) fn witness_plan_results_now(&mut self, book: &Book) {
        let after = self
            .draft
            .as_ref()
            .map_or_else(String::new, |draft| draft.body.as_str().to_owned());
        self.witness_plan_results(after, book);
    }

    /// The plan's results end at the next edit of the note or the timeline events. They end as
    /// the results of the folder that issued them (`PlanWitness::root`), whatever folder is
    /// open now: after a change of the session folder they would else stay, and come back.
    pub(super) fn end_plan_results_after_edits(&mut self, book: &Book) {
        if let Some(witness) = &self.plan_notice_state
            && (self
                .draft
                .as_ref()
                .is_none_or(|draft| !draft.body.same_words(&witness.body))
                || book.events() != witness.events)
        {
            self.plan_marks.owner_changed(&kept::PlanOwner {
                root: witness.root.clone(),
                kind: PlanKind::DeletedRun,
            });
            self.removed_event_in_plan = false;
            self.plan_notice_state = None;
        }
    }

    /// The deletion's result. While it shows, it replaces the result of the removal action it
    /// follows, when that removal is of this run's own event.
    fn record_deleted_run(
        &mut self,
        book: &Book,
        deleted: crate::encounter_run::DeletedRun,
        run: Option<Uuid>,
    ) {
        let replaces = removal_replaced_by(book, run);
        Self::mark_plan(
            &mut self.plan_marks,
            self.folder.as_deref(),
            Held::DeletedRun { deleted, replaces },
        );
        self.wants_runs_refresh = true;
    }

    /// One step, one result: decided each draw from the two live results. The book's removal
    /// result hides only while the deletion result that followed that same removal action
    /// shows. A new removal, even of the same event, is another action and shows.
    fn removal_superseded(&self, book: &Book) -> bool {
        match self.plan_mark(PlanKind::DeletedRun) {
            Some(Held::DeletedRun {
                replaces: Some(action),
                ..
            }) => book.removal_action() == Some(*action),
            _ => false,
        }
    }

    /// Put the deleted run's file back, and say whether it is back: then its result ends, and a
    /// removal result it replaced returns. A refused restore keeps the result, with its Undo.
    fn undo_deleted_run(&mut self, held: &Held) -> bool {
        let Held::DeletedRun { deleted, .. } = held else {
            return false;
        };
        match deleted.restore() {
            Ok(()) => {
                self.wants_runs_refresh = true;
                true
            }
            Err(error) => {
                self.rename_problem = Some(error);
                false
            }
        }
    }

    fn deleted_run_words(&self) -> Option<(Tone, String)> {
        let Some(Held::DeletedRun { deleted, .. }) = self.plan_mark(PlanKind::DeletedRun) else {
            return None;
        };
        let tone = if deleted.unsent.is_empty() {
            Tone::Success
        } else {
            Tone::Warning
        };
        Some((tone, deleted.message()))
    }

    fn deleted_run_message<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::SessionAct>,
    ) {
        if let Some((tone, words)) = self.deleted_run_words() {
            let undo =
                UndoStep::of(Verb::Delete, "run").pressed_as(pressed(FooterAct::UndoDeletedRun));
            let words = as_sentence(&words);
            self.plan_line(frame, messages, PlanKind::DeletedRun, || {
                if tone == Tone::Success {
                    Said::new(words).undo(undo).into()
                } else {
                    KeptOutcome::Fault(FaultMessage::new(&PlanFault::Check(words)), undo)
                }
            });
        }
    }

    /// What can be undone in the plan: the event just added or just removed, a deleted run, and
    /// a rest's ruling. Round 28 (rows 29, 77, 78a, 131): each is in the footer, never in a
    /// row, and a ruling's result stays while its Undo is live, open or closed.
    fn plan_messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::SessionAct>,
        book: &Book,
        session: Option<Uuid>,
        plan: &Plan<'_>,
        planned: &[(String, bool)],
    ) {
        self.deleted_run_message(frame, messages);
        // The newest Add result of an event of this session (the book ends one at the next act
        // on its event, or when the file changes it): its kept line, made again only when the
        // store, the book or the saved-run facts changed.
        let added = book.added_in(session);
        let inputs = (book.revision(), plan.saved_runs_revision);
        let notes = &self.notes;
        let view = &mut self.added_view;
        let projection = added.as_ref().map(|key| {
            view.refresh(&book.results.acts, key, inputs, |shown| {
                let just = shown.value();
                // The session it is in, named only when the line is made.
                let to = Self::session_name(notes, session);
                let restores = just.event().restores.then(|| {
                    timeline::fights_that_keep_hp(book.events(), session, plan.saved_runs)
                });
                let words = as_sentence(&added_message(just.label(), to.as_deref(), restores));
                Said::new(words)
                    .undo(
                        UndoStep::of(Verb::Add, just.label())
                            .pressed_as(pressed(FooterAct::UndoAdd)),
                    )
                    .into()
            })
        });
        if let Some((key, projection)) = added.as_ref().zip(projection)
            && let Ok(Some(line)) = book.results.acts.present(frame, projection, key, inputs)
        {
            messages.kept(line);
        } else if !self.removal_superseded(book)
            && let Some(shown) = book.results.removal.get(&book.file())
        {
            let days = timeline::day_numbers(book.events());
            let label = shown.value().label().to_owned();
            let words = as_sentence(&removed_event_words(book, session, &days, &label, planned));
            // M-N1.7: the Undo names the event, as Timeline's line of the same removal does.
            messages.kept(shown.outcome(frame, |_| {
                Said::new(words)
                    .undo(
                        UndoStep::of(Verb::Delete, label)
                            .pressed_as(pressed(FooterAct::UndoRemove)),
                    )
                    .into()
            }));
        }
        if let Some(rest) = book.rest_undo_id().filter(|id| {
            book.events()
                .iter()
                .any(|event| event.id == *id && event.is_in(session))
        }) {
            timeline::page::ruling_line(
                frame,
                messages,
                book,
                rest,
                pressed(FooterAct::UndoRuling),
            );
        }
    }

    /// The open played fight's summary, read again only for another run or another answer of
    /// its run folder. Returns the run's file, when the folder found it.
    pub(super) fn keep_fight(&mut self, run: Uuid, plan: &Plan<'_>) -> Option<std::path::PathBuf> {
        // R41 (round 30 review F2): the run's file as the folder says now, with the folder's
        // cause typed. The kept summary belongs to this run AND this answer: when the answer
        // changes (the folder comes back, goes, or the file moves), the summary is read again.
        let found = match (&plan.run_directory, &self.campaign) {
            (Some(directory), Some(campaign)) => Some(crate::encounter_run::find_run_typed(
                directory,
                campaign.id,
                run,
            )),
            _ => None,
        };
        let path = found
            .as_ref()
            .and_then(|found| found.as_ref().ok())
            .cloned();
        if self
            .fight
            .as_ref()
            .is_none_or(|(id, kept, _, _)| *id != run || *kept != found)
        {
            let result = match (&found, &self.campaign) {
                (Some(Ok(path)), Some(campaign)) => {
                    fight_summary(path, campaign.id).map_err(FightFault::Other)
                }
                (Some(Err(crate::encounter_run::FindRunFault::Folder(folder))), _) => {
                    Err(FightFault::Folder(folder.clone()))
                }
                (Some(Err(crate::encounter_run::FindRunFault::File(words))), _) => {
                    Err(FightFault::Other(words.clone()))
                }
                _ => Err(FightFault::Other(
                    "The run folder is not available.".to_owned(),
                )),
            };
            let revision = result
                .as_ref()
                .map_or(0, |summary| log_revision(&summary.log));
            self.fight = Some((run, found, result, revision));
        }
        path
    }
}

/// A player's whole line in a played fight's block: name, HP, temporary HP, absence and
/// conditions (the cell's hover).
fn fight_row_detail(row: &crate::encounter_run::FightRow) -> String {
    let known = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
    let hp = crate::design::fraction(known(row.hp), known(row.max_hp));
    let mut detail = format!("{}: {hp} HP", row.name);
    if row.temporary_hp > 0 {
        detail.push_str(&format!(" · {}", design::temp_hp_text(row.temporary_hp)));
    }
    if !row.present {
        detail.push_str(" · Absent");
    }
    for condition in &row.conditions {
        detail.push_str(&format!(" · {}", condition.words()));
    }
    detail
}

/// One player of a played fight's block, for the plan view: the first name, HP and
/// its max, temporary HP, and the whole line (`fight_row_detail`).
pub struct FightCell {
    pub first: String,
    pub hp: Option<i64>,
    pub max: Option<i64>,
    pub temp: i64,
    pub detail: String,
}

/// The played fight's players in the party's order, as the block lists them.
pub(super) fn fight_cells(
    summary: &crate::encounter_run::FightSummary,
    party: &[Uuid],
) -> Vec<FightCell> {
    in_party_order(&summary.rows, party)
        .into_iter()
        .map(|row| FightCell {
            first: row
                .name
                .split_whitespace()
                .next()
                .unwrap_or(&row.name)
                .to_owned(),
            hp: row.hp,
            max: row.max_hp,
            temp: row.temporary_hp,
            detail: fight_row_detail(row),
        })
        .collect()
}

/// The plain line of a played fight's fault, as its block says it (`fight_block`), for the plan
/// view: the folder's cause in Encounters' words and tone (R41), or that the run
/// cannot be read.
pub(super) fn fight_fault_line(fault: &FightFault) -> design::outcome::plain::PlainLine<()> {
    match fault {
        FightFault::Folder(folder) => {
            let fault = PlanFault::Toned(as_sentence(&folder.message()), folder.severity());
            FaultMessage::new(&fault).into_plain()
        }
        FightFault::Other(error) => {
            let words = as_sentence(&format!("This fight’s run cannot be read. {error}"));
            Notice::new(words).into_plain()
        }
    }
}

/// How many Log lines a played fight's block holds (`log_view`): as many as a third of the
/// reader's measure, each a line and the gap after it, and at least the newest entry and the
/// notice.
pub fn log_room(line: f32, gap: f32) -> usize {
    ((design::READER_MEASURE / 3.0 + gap) / (line + gap))
        .floor()
        .max(2.0) as usize
}

/// The Log's last line when it leaves entries out or cuts one: what Whole run has.
pub fn log_notice(left_out: usize) -> String {
    match left_out {
        0 => "Whole run has every line whole.".to_owned(),
        1 => "Whole run has 1 more line.".to_owned(),
        more => format!("Whole run has {more} more lines."),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::sessions::Draft;
    use crate::timeline::Kind;
    use std::{fs, path::PathBuf};

    #[test]
    fn iter23_s_fk4_final_hp_follows_the_party_order() {
        let row = |name: &str, id: u128, player: bool| crate::encounter_run::FightRow {
            id: Uuid::from_u128(id),
            name: name.to_owned(),
            player,
            hp: Some(1),
            max_hp: Some(2),
            temporary_hp: 0,
            conditions: Vec::new(),
            present: true,
            concentration: false,
        };
        let rows = [
            row("Kestrel Dunmoor", 3, true),
            row("Cinder Wolf", 9, false),
            row("Former Member", 8, true),
            row("Iselle Marrowind", 2, true),
            row("Brannoch Vale", 1, true),
        ];
        let party = [1, 2, 3].map(Uuid::from_u128);
        let names: Vec<_> = in_party_order(&rows, &party)
            .into_iter()
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Brannoch Vale",
                "Iselle Marrowind",
                "Kestrel Dunmoor",
                "Former Member"
            ]
        );
    }

    fn plan_note(
        folder: &std::path::Path,
        number: u32,
        title: &str,
        date: &str,
        template: &str,
    ) -> crate::sessions::Note {
        crate::sessions::create_note(
            folder,
            &crate::sessions::NewNote {
                number,
                title,
                date,
                template,
                campaign: "Marches",
            },
        )
        .unwrap()
    }

    fn legacy_plan_run(name: &str) -> crate::encounter_run::SavedRunInfo {
        crate::encounter_run::SavedRunInfo {
            id: Some(Uuid::new_v4()),
            label: "Round 2".into(),
            ..crate::encounter_run::SavedRunInfo::fixture(
                "legacy.json",
                name,
                crate::encounter_run::Standing::Unfinished,
            )
        }
    }

    fn planned_fight(name: &str, path: &str) -> PlanFight {
        PlanFight::unprepared(uuid::Uuid::new_v4(), name.into(), path.into())
    }

    /// A plan row holds its own link's place (`Planned::link`). A link in a heading of the plan
    /// is a row, as the plan shows it: `Remove from plan` of that row takes the heading's
    /// link and leaves a later line to the same fight. A row whose line changed since the row
    /// was made is refused with its reason, and the note keeps its words.
    #[test]
    fn remove_takes_the_rows_own_link_and_refuses_a_changed_line() {
        use crate::sessions::page::gpui_facade::{PlanAct, PlanRow, SceneEdit};
        let dir = tempfile::tempdir().unwrap();
        let note = plan_note(
            dir.path(),
            1,
            "One",
            "2026-11-01",
            "## Plan for tonight\n\n### [[Bridge Ambush]] at dusk\n\n- [[Bridge Ambush]]\n\n```\n[[Ash Pack]]\n```\n",
        );
        let fights = [planned_fight(
            "Bridge Ambush",
            "Encounters/Bridge Ambush.md",
        )];
        let group = crate::encounter_run::RunGroup::empty(
            Uuid::new_v4(),
            "Group.md".into(),
            "Ash Pack".into(),
        );
        let groups = [std::sync::Arc::new(crate::encounter_run::RunGroup {
            side: "enemies".into(),
            ..group
        })];
        let still = crate::design::memo::Revised::new(()).revision();
        let plan = Plan {
            targets: targets(&fights, &groups),
            fights: &fights,
            groups: &groups,
            ..Plan::empty(still)
        };
        let mut book = Book::default();
        let mut page = Sessions {
            selected: Some(note.id),
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            folder: Some(dir.path().to_owned()),
            draft: Some(Draft::open(&note.path, note.id).unwrap()),
            ..Sessions::default()
        };
        let words = |page: &Sessions| page.draft.as_ref().unwrap().body.as_str().to_owned();
        let projection = page.plan_projection(&book, Some(note.id), &plan, None);
        let rows: Vec<&str> = projection
            .planned
            .iter()
            .map(|planned| planned.name.as_str())
            .collect();
        assert_eq!(
            rows,
            ["Bridge Ambush", "Bridge Ambush"],
            "a link in a heading of the plan is a row"
        );
        assert!(
            projection.planned_groups.is_empty(),
            "a group link in a code block is the DM's example, not a planned group"
        );
        let before = words(&page);
        let read = page.gv_plan(&mut book, &plan, None).read;
        let first_row = PlanAct::RemoveFight(read.at(0), "Bridge Ambush".into());
        page.remove_planned_fight((0, "Bridge Ambush".into()), &projection.planned);
        assert_eq!(
            words(&page),
            before.replace("### [[Bridge Ambush]] at dusk", "### Bridge Ambush at dusk"),
            "Remove takes the row's own link, in the heading"
        );
        let after = words(&page);
        page.gv_plan_act(
            first_row,
            &mut book,
            &plan,
            None,
            &crate::state_context::StateContext::new(),
        );
        assert_eq!(
            words(&page),
            after,
            "a stale row cannot take the next link with the same name"
        );
        page.gv_plan_act(
            PlanAct::TogglePlanned(read.at(0), fights[0].path.clone()),
            &mut book,
            &plan,
            None,
            &crate::state_context::StateContext::new(),
        );
        assert!(
            !page.open_planned.contains_key(&note.id),
            "a stale press cannot open the other occurrence"
        );
        let undo = page
            .gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None)
            .into_iter()
            .find(|line| line.words == "Removed “Bridge Ambush” from the plan.")
            .and_then(|line| line.press_undo())
            .expect("the removed fight has a named result and Undo");
        // The rows of the words now; then the second row's line changes before its Remove.
        let projection = page.plan_projection(&book, Some(note.id), &plan, None);
        let changed =
            words(&page).replace("- [[Bridge Ambush]]\n", "- [[Bridge Ambush]] at the ford\n");
        let draft = page.draft.as_mut().unwrap();
        let _ = draft.body.own_words(changed.clone(), None);
        draft.edited();
        page.remove_planned_fight((0, "Bridge Ambush".into()), &projection.planned);
        assert_eq!(words(&page), changed, "a changed line keeps its words");
        assert_eq!(
            page.notice().map(|notice| notice.words.as_str()),
            Some("Bridge Ambush was not removed: its plan line changed. Try again."),
        );
        page.follow_note_change();
        assert!(page.note_changes.is_empty(), "an edit ends the removal");
        page.add_link_to_plan("[[Group|the wolves]]").unwrap();
        let arrivals = page.tonight_groups(still, || plan.targets.clone());
        assert_eq!(
            **arrivals,
            [groups[0].id].into(),
            "Arrivals uses the group file"
        );
        page.tonight_groups(still, || panic!("a quiet frame resolved the plan again"));
        let next = crate::design::memo::Revised::new(()).revision();
        assert!(
            page.tonight_groups(next, || targets(&fights, &[]))
                .is_empty(),
            "a removed group leaves Arrivals"
        );
        assert_eq!(
            **page.tonight_groups(still, || plan.targets.clone()),
            **arrivals
        );
        let projection = page.plan_projection(&book, Some(note.id), &plan, None);
        page.remove_planned_group(
            "Ash Pack".into(),
            &projection.planned_groups[0],
            &plan.targets,
        );
        assert_eq!(words(&page), changed, "Remove takes only the group path");
        page.gv_plan_press(undo, &mut book, &plan);
        assert_eq!(
            words(&page),
            changed,
            "a stale press cannot take back a group's removal"
        );
        assert!(
            page.gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None)
                .iter()
                .any(|line| {
                    line.undo
                        .as_ref()
                        .is_some_and(|undo| undo.label == "Undo remove Ash Pack")
                })
        );
        assert!(
            page.tonight_groups(still, || plan.targets.clone())
                .is_empty(),
            "the edited note ends the cached offer"
        );
        let other = plan_note(dir.path(), 2, "Two", "2026-11-02", "Other words.\n");
        page.selected = Some(other.id);
        page.draft = Some(Draft::open(&other.path, other.id).unwrap());
        assert!(
            page.tonight_groups(still, || plan.targets.clone())
                .is_empty()
        );
        let text = fs::read_to_string(&note.path).unwrap();
        fs::write(&note.path, format!("{text}\n- [[Group.md|wolves]]\n")).unwrap();
        page.played_plan
            .as_mut()
            .unwrap()
            .follow_disk(&mut page.played_reads);
        assert_eq!(
            **page.tonight_groups(still, || plan.targets.clone()),
            **arrivals,
            "Arrivals follows tonight’s file while another session is open"
        );
        assert_eq!(page.selected, Some(other.id));

        page.gv_note_set("## Plan for tonight\n\n- [ ] First\n");
        let view = page.gv_plan(&mut book, &plan, None);
        let scene = view
            .rows
            .iter()
            .find_map(|row| match row {
                PlanRow::Scene(scene) => Some(view.read.at(scene.line)),
                _ => None,
            })
            .unwrap();
        let replacement = "## Plan for tonight\n\n- [ ] Second\n";
        page.gv_note_set(replacement);
        let ctx = crate::state_context::StateContext::new();
        let mut press =
            |page: &mut Sessions, act| page.gv_plan_act(act, &mut book, &plan, None, &ctx);
        press(&mut page, PlanAct::SceneTick(scene));
        assert_eq!(
            words(&page),
            replacement,
            "the old checkbox cannot tick a replacement scene"
        );

        press(&mut page, PlanAct::OpenScene);
        let (input, _) = page.scene_drafts.field(page.selected).unwrap();
        press(
            &mut page,
            PlanAct::Scene(input, SceneEdit::Words("At the bridge".into())),
        );
        press(&mut page, PlanAct::Scene(input, SceneEdit::Close));
        press(&mut page, PlanAct::OpenScene);
        press(&mut page, PlanAct::Scene(input, SceneEdit::Add));
        assert_eq!(
            words(&page),
            replacement,
            "a delayed Enter cannot submit a reopened draft"
        );
        assert_eq!(page.scene_drafts.line(), Some((other.id, "At the bridge")));
    }

    /// Review of PR 284, finding 1: the mark is one whole comment and nothing else. The DM's
    /// words after it stay in Read, in `Remove from plan` and in the line acts that treat the
    /// line as its text; half a mark is no mark, and its line shows as it is.
    #[test]
    fn pr284_review_words_after_the_mark_stay() {
        let mark = "<!-- splat:check journey=t-road at=24 sum=12345678 -->";
        let body =
            format!("## Plan for tonight\n- [[Bridge Ambush]] {mark} Bring silver weapons.\n");
        let fights = [planned_fight(
            "Bridge Ambush",
            "Encounters/Bridge Ambush.md",
        )];
        let removed = unlink_planned_fight(&body, "Bridge Ambush", 0);
        assert_eq!(
            removed,
            body.replace("[[Bridge Ambush]]", "Bridge Ambush"),
            "Remove from plan keeps the line's words"
        );
        let shown = super::super::compact_plan_for_reading(&body, &fights, &[], &[], true);
        assert!(shown.contains("Bring silver weapons."), "{shown:?}");
        // An isolated marked line is a planned link: Read folds it, Remove takes it whole.
        let alone = format!("## Plan for tonight\n- [[Bridge Ambush]] {mark}\n");
        assert_eq!(
            unlink_planned_fight(&alone, "Bridge Ambush", 0),
            "## Plan for tonight\n"
        );
        let folded = super::super::compact_plan_for_reading(&alone, &fights, &[], &[], true);
        assert!(!folded.contains("Bridge"), "{folded:?}");
        // A link in a code block in the plan is the DM's example: Remove takes the plan's own
        // line, and Read keeps a plan with a code block as it is.
        let example = "```\n- [[Bridge Ambush]]\n```\n";
        let fenced = format!("## Plan for tonight\n{example}- [[Bridge Ambush]] {mark}\n");
        assert_eq!(
            unlink_planned_fight(&fenced, "Bridge Ambush", 0),
            format!("## Plan for tonight\n{example}"),
            "Remove takes the line outside the code block"
        );
        let with_code = format!("## Plan for tonight\n- [[Bridge Ambush]]\n{example}");
        assert_eq!(
            super::super::compact_plan_for_reading(&with_code, &fights, &[], &[], true),
            with_code,
            "a plan with a code block is not folded"
        );
        let half = "## Plan for tonight\n- [[Bridge Ambush]] <!-- splat:check journey=t-road\n";
        assert_eq!(
            super::super::compact_plan_for_reading(half, &fights, &[], &[], true),
            half,
            "half a mark is the line's own text"
        );
        // The done box, a rename by `Edit encounter`, and a line change keep the rest byte for
        // byte: they act on the line as its text.
        let line = format!("- [ ] [[Bridge Ambush]] {mark} Bring silver weapons.");
        assert_eq!(
            crate::sessions::ticked(&line, true),
            line.replacen("[ ]", "[x]", 1)
        );
        let mut renamed = line.clone();
        crate::sessions::rename_links(&mut renamed, "Bridge Ambush", "Ford Ambush");
        assert_eq!(renamed, line.replace("Bridge", "Ford"));
    }

    fn bridge() -> RoadFight {
        RoadFight {
            source: None,
            name: "Bridge Ambush".into(),
            targets: targets(
                &[planned_fight(
                    "Bridge Ambush",
                    "Encounters/Bridge Ambush.md",
                )],
                &[],
            ),
            runs: SavedRuns::default(),
        }
    }

    /// A session note whose plan holds two marked lines for Bridge Ambush, at hours 0 and 24 of
    /// one two-day journey, a played fight called Scouts, and the Timeline saved beside it.
    fn two_marked_lines() -> (
        tempfile::TempDir,
        Sessions,
        Book,
        [checks::RoadMark; 2],
        String,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let note = plan_note(dir.path(), 1, "Road", "2026-11-12", "## Plan for tonight\n");
        let session = Some(note.id);
        let mut b = Book::default();
        b.open(Some(dir.path()));
        b.add(Kind::Day, session);
        let road = b.add(Kind::Travel, session);
        let e = b.event_mut(&road).unwrap();
        e.duration = "2 days".into();
        e.checks = [0, 24]
            .map(|at| timeline::Check::new(at, "16 · [[Bridge Ambush]] waits.".into()))
            .to_vec();
        let marks = [0, 1].map(|at| checks::RoadMark::new(&road, &e.checks[at]).unwrap());
        let text = fs::read_to_string(&note.path).unwrap().replace(
            "## Plan for tonight",
            &format!(
                "## Plan for tonight\n- [[Bridge Ambush]] {}\n- [[Bridge Ambush]] {}",
                marks[0].comment(),
                marks[1].comment()
            ),
        );
        fs::write(&note.path, text).unwrap();
        let sessions = Sessions {
            selected: session,
            notes: crate::design::memo::Revised::new(vec![note]),
            ..Sessions::default()
        };
        let id = b.add(Kind::Encounter, session);
        let played = b.event_mut(&id).unwrap();
        played.title = "Scouts".into();
        played.run = Some(Uuid::from_u128(123));
        b.save();
        (dir, sessions, b, marks, id)
    }

    /// Outside the app, Scouts becomes Bridge Ambush: under the plan's rule it takes the first
    /// marked line.
    fn rename_scouts_outside(dir: &std::path::Path, id: &str) {
        let mut outside = Book::default();
        outside.open(Some(dir));
        outside.event_mut(id).unwrap().title = "Bridge Ambush".into();
        outside.touch();
        outside.save();
    }

    fn begin(b: &mut Book, session: Option<Uuid>, within: &timeline::Within) -> Uuid {
        let setup = timeline::RunFact {
            id: Uuid::from_u128(456),
            copied_from: None,
            name: "Bridge Ambush".into(),
            round: 1,
            state: timeline::RunState::Setup,
            steps: 1,
        };
        let running = timeline::RunFact {
            state: timeline::RunState::Running,
            ..setup.clone()
        };
        b.record_change(Some(&setup), &running, session, Some(within));
        running.id
    }

    fn fight_start(b: &Book, run: Uuid) -> Option<u64> {
        let at = b.events().iter().position(|e| e.run == Some(run)).unwrap();
        timeline::clock(b.events())[at]
    }

    /// Review round 2, finding 1: Begin takes the plan line that the played fights on disk give,
    /// in the same read that checks the journey, not a count kept in memory.
    #[test]
    fn pr284_r2_begin_uses_current_occurrence() {
        let (dir, sessions, mut b, [_, second], id) = two_marked_lines();
        let session = sessions.selected;
        // A typed journey note waits for its pause, so the Timeline in memory is not read again.
        let road = second.place(b.events(), session).unwrap().journey;
        b.event_mut(&road).unwrap().notes = "Fog on the road.".into();
        b.touch();
        rename_scouts_outside(dir.path(), &id);
        let (mark, within) = sessions
            .road_at_begin(&b, session, &bridge())
            .unwrap()
            .unwrap();
        assert_eq!(mark, second, "the first line is taken by the renamed fight");
        let run = begin(&mut b, session, &within);
        assert_eq!(
            sessions.confirm_road(&mut b, session, run, &bridge(), &mark),
            None
        );
        assert!(b.error.is_none(), "{:?}", b.error);
        assert_eq!(fight_start(&b, run), Some(1440), "Day 2, 00:00");
    }

    /// Review round 2, finding 4: a change that lands after Begin's read meets the production
    /// check after the save's merge, which sends the fight after the session's last event. Here
    /// the outside rename lands then: the fight's plan line is now the second one.
    #[test]
    fn pr284_r2_confirm_road_moves_a_fight_whose_line_changed_after_begin() {
        let (dir, sessions, mut b, [first, _], id) = two_marked_lines();
        let session = sessions.selected;
        let (mark, within) = sessions
            .road_at_begin(&b, session, &bridge())
            .unwrap()
            .unwrap();
        assert_eq!(mark, first);
        let run = begin(&mut b, session, &within);
        rename_scouts_outside(dir.path(), &id);
        assert_eq!(
            sessions.confirm_road(&mut b, session, run, &bridge(), &mark),
            Some(checks::OffRoad::Changed)
        );
        assert_eq!(
            fight_start(&b, run),
            Some(2 * 1440),
            "after the journey, not Day 1"
        );
        assert!(
            !fs::read_to_string(dir.path().join("Timeline.md"))
                .unwrap()
                .contains("journey=")
        );
    }

    /// Review round 2, finding 2: a fight with no mark gets nothing about travel, also when its
    /// note cannot be read at Begin.
    #[test]
    fn pr284_r2_plain_fight_has_no_travel_notice() {
        let dir = tempfile::tempdir().unwrap();
        let note = plan_note(
            dir.path(),
            1,
            "Plain evening",
            "2026-11-12",
            "## Plan for tonight\n- [[Bridge Ambush]]\n",
        );
        let session = Some(note.id);
        let sessions = Sessions {
            selected: session,
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            draft: Some(Draft::open(&note.path, note.id).unwrap()),
            ..Sessions::default()
        };
        let book = Book::default();
        assert_eq!(sessions.road_mark(session, &bridge(), &[]), None);
        fs::remove_file(&note.path).unwrap();
        assert_eq!(sessions.road_mark(session, &bridge(), &[]), None);
        assert_eq!(
            sessions.road_at_begin(&book, session, &bridge()),
            None,
            "an ordinary fight must not get a travel notice when its note goes"
        );
    }

    /// Review round 2, finding 3: a marked line that the DM turns into a done scene shows its
    /// words, never the mark, in Add to Log's field; the line itself keeps the mark.
    #[test]
    fn pr284_r2_scene_log_hides_mark() {
        let line = "- [x] [[Captain Varra]] <!-- splat:check journey=t-road at=24 sum=12345678 --> Bring silver weapons.";
        let body = format!("## Plan for tonight\n{line}\n");
        let model = PlanModel::build(&body, &[], &[], None);
        let ModelLine::Scene(scene) = &model.lines[0] else {
            panic!("a scene")
        };
        assert_eq!(
            words_outside_links(&scene.task.words),
            "Bring silver weapons."
        );
        assert_eq!(scene.task.line, line, "acts on the line keep it whole");
    }

    /// Review round 2, finding 3: Lookup's search of session notes shows found lines as they
    /// read, so a plan line's mark is not among its words.
    #[test]
    fn pr284_r2_search_shows_no_mark() {
        let dir = tempfile::tempdir().unwrap();
        let note = plan_note(
            dir.path(),
            1,
            "Road",
            "2026-11-12",
            "## Plan for tonight\n- [[Bridge Ambush]] <!-- splat:check journey=t-road at=24 sum=12345678 --> Bring silver weapons.\n",
        );
        let mut sessions = Sessions {
            folder: Some(dir.path().to_owned()),
            ..Sessions::default()
        };
        sessions.refresh();
        let book = Book::default();
        let mut lookup = crate::lookup::Lookup::default();
        let mut seen = None;
        sessions.follow_written(&book, &mut lookup, &mut seen);
        let revision = lookup.written_revision();
        let original = std::fs::read_to_string(&note.path).unwrap();
        std::fs::write(
            &note.path,
            original.replace("silver weapons", "iron swords"),
        )
        .unwrap();
        // Opening Lookup keeps the list snapshot while a new file read is pending.
        lookup.toggle();
        sessions.follow_written(&book, &mut lookup, &mut seen);
        assert_eq!(lookup.written_revision(), revision);
        let written = sessions.written(&book);
        let text = &written[0].text;
        assert!(
            text.contains("Bring silver weapons.") && !text.contains("splat:check"),
            "{text:?}"
        );
        sessions.refresh();
        sessions.follow_written(&book, &mut lookup, &mut seen);
        assert!(lookup.written_at(0).unwrap().text.contains("iron swords"));
        sessions.select(Some(note.id));
        sessions.gv_note_set("New words only in the draft.");
        sessions.follow_written(&book, &mut lookup, &mut seen);
        assert!(
            lookup
                .written_at(0)
                .unwrap()
                .text
                .contains("New words only in the draft.")
        );
    }

    /// Review finding 2: Begin reads the session note as the file holds it at that moment, not
    /// the open draft, which can be older.
    #[test]
    fn pr284_review_begin_reads_current_note() {
        let dir = tempfile::tempdir().unwrap();
        let note = plan_note(dir.path(), 1, "Road", "2026-11-12", "## Plan for tonight\n");
        let session = Some(note.id);
        let mut b = Book::default();
        b.add(Kind::Day, session);
        let road = b.add(Kind::Travel, session);
        let e = b.event_mut(&road).unwrap();
        e.duration = "2 days".into();
        e.checks = vec![timeline::Check::new(
            24,
            "16 · [[Bridge Ambush]] waits.".into(),
        )];
        let mark = checks::RoadMark::new(&road, &e.checks[0]).unwrap();
        let text = fs::read_to_string(&note.path).unwrap().replace(
            "## Plan for tonight",
            &format!(
                "## Plan for tonight\n- [[Bridge Ambush]] {}",
                mark.comment()
            ),
        );
        fs::write(&note.path, &text).unwrap();
        let sessions = Sessions {
            selected: session,
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            draft: Some(Draft::open(&note.path, note.id).unwrap()),
            ..Sessions::default()
        };
        assert_eq!(
            sessions.road_mark(session, &bridge(), b.events()),
            Some(mark.clone())
        );
        fs::write(
            &note.path,
            text.replace("[[Bridge Ambush]]", "[[Encounters/Bridge Ambush|ford]]"),
        )
        .unwrap();
        assert_eq!(
            sessions.road_mark(session, &bridge(), b.events()),
            Some(mark.clone()),
            "a path link keeps its journey check"
        );
        // Obsidian takes the mark off this plan line before Begin combat.
        fs::write(&note.path, text.replace(&mark.comment(), "")).unwrap();
        assert_eq!(sessions.road_mark(session, &bridge(), b.events()), None);
        fs::remove_file(&note.path).unwrap();
        assert_eq!(
            sessions.road_mark(session, &bridge(), b.events()),
            None,
            "a note that cannot be read says nothing about travel"
        );
    }

    /// The plan's fights with the name fallback resolved over `runs`, as `Encounters::plan_fights`
    /// resolves it (`encounters::resolve_unsourced`).
    fn resolved(
        mut fights: Vec<PlanFight>,
        runs: Vec<crate::encounter_run::SavedRunInfo>,
    ) -> Vec<PlanFight> {
        let runs = crate::saved_runs::SavedRuns::new(runs);
        crate::encounters::resolve_unsourced(
            &mut fights,
            &crate::saved_runs::RunsNow::new(None, &runs),
        );
        fights
    }

    #[test]
    fn iter9_c2_legacy_recovery_copy_matches_the_unique_planned_fight() {
        let fights = || vec![planned_fight("Bridge Ambush", "Bridge.md")];
        let mut run = legacy_plan_run("Bridge Ambush · saved 03:00:00 (2)");
        let id = run.id;
        assert_eq!(
            planned_saved_run(&resolved(fights(), vec![run.clone()])[0]).and_then(|run| run.id),
            id,
            "FT-1 case A: a legacy recovery copy resumes its unique planned encounter"
        );
        run.standing = crate::encounter_run::Standing::Ended;
        assert!(planned_saved_run(&resolved(fights(), vec![run.clone()])[0]).is_none());
    }

    #[test]
    fn iter9_c2_legacy_run_does_not_guess_between_equal_planned_names() {
        let fights = || {
            vec![
                planned_fight("New encounter", "First.md"),
                planned_fight("New encounter", "Second.md"),
            ]
        };
        let run = legacy_plan_run("New encounter");
        for fight in &resolved(fights(), vec![run.clone()]) {
            assert!(
                planned_saved_run(fight).is_none(),
                "FT-1 case B: neither equal-named plan row can claim the legacy run"
            );
        }
        let mut sourced = fights();
        sourced[0].saved = Some(run.clone());
        assert_eq!(
            planned_saved_run(&resolved(sourced, vec![run.clone()])[0]).and_then(|run| run.id),
            run.id,
            "An existing source-ID match still takes priority"
        );
    }

    #[test]
    fn group_removal_deletes_only_an_isolated_plan_link() {
        let mut body =
            "## Plan for tonight\n- [[Rival Team]]\n## Notes\n- [[Rival Team]]\n".to_owned();
        unlink_group(&mut body, "Rival Team");
        assert_eq!(body, "## Plan for tonight\n## Notes\n- [[Rival Team]]\n");
        let mut body = "## Plan for tonight\nMeet [[Rival Team|the rivals]] at dusk.\n".to_owned();
        unlink_group(&mut body, "Rival Team");
        assert_eq!(body, "## Plan for tonight\nMeet the rivals at dusk.\n");
        let mut mixed =
            "[[Rival Team]]\n## Plan for tonight\n- [[Groups/Rival Team|the rivals]]\n".to_owned();
        unlink_group(&mut mixed, "Rival Team");
        assert_eq!(
            mixed, "[[Rival Team]]\n## Plan for tonight\n",
            "a group name in the recap leaves its plan path removable"
        );
    }

    #[test]
    fn removing_one_planned_fight_keeps_other_links_prose_and_sections() {
        let body = "## Recap of last time\n- [[Bridge]]\n## Plan for tonight\n- [[Bridge]]\n- [[Bridge]]\nMeet [[Bridge|the guard]] at dusk.\n- [[Shrine]]\n## What happened\n- [[Bridge]]\n";
        let changed = unlink_planned_fight(body, "Bridge", 1);
        assert_eq!(
            changed,
            body.replacen("- [[Bridge]]\n- [[Bridge]]", "- [[Bridge]]", 1)
        );
        assert_eq!(
            unlink_planned_fight(body, "Bridge", 2),
            body.replace(
                "Meet [[Bridge|the guard]] at dusk.",
                "Meet the guard at dusk."
            )
        );
        assert_eq!(unlink_planned_fight(body, "Missing", 0), body);
    }

    #[test]
    fn fmt_f1_unlink_plan_task_removes_whole_line_only_in_plan() {
        let body = "## Recap\n- [ ] [[Bridge]]\n## Plan for tonight\n- [ ] [[Bridge]]\n- [x] [[Bridge|Again]]\nMeet [[Bridge]] at dusk.\n## What happened\n- [ ] [[Bridge]]\n";
        assert_eq!(
            unlink_planned_fight(body, "Bridge", 0),
            body.replacen(
                "## Plan for tonight\n- [ ] [[Bridge]]\n",
                "## Plan for tonight\n",
                1
            )
        );
        assert_eq!(
            unlink_planned_fight(body, "Bridge", 1),
            body.replace("- [x] [[Bridge|Again]]\n", "")
        );
        assert_eq!(
            crate::sessions::each_linked_name("- [ ] [[Bridge]]\n- [x] [[Shrine]]"),
            ["Bridge", "Shrine"]
        );
    }

    /// When a note is renamed outside Splat, the folder scan
    /// follows the one note with that ID, and the Undo's file goes with it. A copy that claims
    /// the ID, and wins by its plainer name, does not take the Undo.
    #[test]
    fn undo_remove_follows_a_moved_note_and_not_a_copy() {
        for copy in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let note = plan_note(
                dir.path(),
                1,
                "One",
                "2026-11-01",
                "## Plan for tonight\n\n- [[Bridge]]\n",
            );
            let draft = Draft::open(&note.path, note.id).unwrap();
            let original = fs::read(&note.path).unwrap();
            let words = draft.body.as_str();
            let link =
                crate::sessions::plan_links_in(words, &crate::sessions::headings(words)).remove(0);
            let mut sessions = Sessions {
                selected: Some(note.id),
                notes: crate::design::memo::Revised::new(vec![note.clone()]),
                folder: Some(dir.path().to_owned()),
                draft: Some(draft),
                ..Sessions::default()
            };
            sessions.remove_plan_link("Bridge".into(), &link);
            let renamed = dir.path().join("Session 1, at the ford.md");
            fs::rename(&note.path, &renamed).unwrap();
            let plainer = dir.path().join("S.md");
            if copy {
                fs::copy(&renamed, &plainer).unwrap();
            }
            sessions.scan_folder();
            let draft = sessions.draft.as_ref().unwrap();
            let owner = sessions.of_session(Some(note.id));
            let shown = sessions.note_changes[&owner].get(&owner).unwrap();
            let undo = &shown.value().undo;
            assert_eq!(&draft.path, if copy { &plainer } else { &renamed });
            assert_eq!(
                (shown.value().session.session, draft.body.as_str()),
                (sessions.selected, undo.after())
            );
            assert_eq!(undo.live(draft), !copy, "a copy: {copy}");
            let ticket = shown.ticket_for_caller_test();
            sessions.follow_note_change();
            if copy {
                assert!(sessions.note_changes.is_empty(), "a copy cannot offer Undo");
                continue;
            }
            let other = plan_note(
                dir.path(),
                2,
                "Two",
                "2026-11-02",
                "## Plan for tonight\n\n- [[Bridge]]\n",
            );
            sessions.refresh();
            sessions.select(Some(other.id));
            sessions.remove_plan_link("Bridge".into(), &link);
            let other_file = fs::read(&other.path).unwrap();
            assert!(!String::from_utf8_lossy(&other_file).contains("[[Bridge]]"));
            let other_owner = sessions.of_session(Some(other.id));
            let second = sessions.note_changes[&other_owner]
                .get(&other_owner)
                .unwrap()
                .ticket_for_caller_test();
            sessions.select(Some(note.id));
            sessions.undo_note_change(ticket);
            assert_eq!(
                fs::read(&renamed).unwrap(),
                original,
                "Undo followed the rename"
            );
            assert!(sessions.draft.as_ref().unwrap().body.contains("[[Bridge]]"));
            assert_eq!(
                fs::read(&other.path).unwrap(),
                other_file,
                "the other removal stays"
            );
            sessions.select(Some(other.id));
            sessions.follow_note_change();
            assert!(sessions.note_changes.contains_key(&other_owner));
            let outside = format!(
                "{}Edited outside.\n",
                String::from_utf8(other_file).unwrap()
            );
            fs::write(&other.path, &outside).unwrap();
            sessions.undo_note_change(second);
            assert_eq!(fs::read_to_string(&other.path).unwrap(), outside);
            assert!(
                sessions.scenes.fault.is_some(),
                "Undo explains why the outside edit stayed"
            );
        }
    }

    #[test]
    fn a_deleted_run_replaces_a_removal_result_until_the_book_removal_changes() {
        let folder = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        let first = book.add(Kind::Day, None);
        let second = book.add(Kind::Day, None);
        let run = Uuid::from_u128(7);
        book.events_mut()[0].run = Some(run);
        book.remove(&first);
        // The plan's Delete the saved run: the file goes, its result keeps the run's id, and
        // the plan's edit witness is taken after the step.
        let delete = |sessions: &mut Sessions, book: &Book, id: Option<Uuid>| {
            let path = folder.path().join("run.json");
            fs::write(&path, "{}").unwrap();
            let info = crate::encounter_run::SavedRunInfo {
                id,
                seen: Some(splat_campaign::file_batch::Print::of(b"{}")),
                ..crate::encounter_run::SavedRunInfo::fixture(
                    path,
                    "Bridge Ambush",
                    crate::encounter_run::Standing::Unfinished,
                )
            };
            let deleted = crate::encounter_run::DeletedRun::delete(&info).unwrap();
            sessions.record_deleted_run(book, deleted, id);
            sessions.witness_plan_results_now(book);
        };
        let mut sessions = Sessions::default();
        // The deletion's footer line is the plan store's entry, and its Undo acts by the line's
        // ticket.
        let owner = Sessions::plan_owner(sessions.folder.as_deref(), PlanKind::DeletedRun);
        let ticket = |sessions: &Sessions| {
            sessions
                .plan_marks
                .get(&owner)
                .expect("the deletion is in the plan's store")
                .ticket_for_caller_test()
        };
        let undo = |sessions: &mut Sessions, ticket| {
            sessions.undo_plan_mark(Some(ticket), Sessions::undo_deleted_run);
        };
        let undo_last = |sessions: &mut Sessions| undo(sessions, ticket(sessions));
        assert!(!sessions.removal_superseded(&book));
        // A deleted run of another fight, or a run with no id, leaves the removal's result.
        for other in [Some(Uuid::from_u128(8)), None] {
            delete(&mut sessions, &book, other);
            assert!(!sessions.removal_superseded(&book));
            undo_last(&mut sessions);
        }
        // The removed event's own run replaces its result.
        delete(&mut sessions, &book, Some(run));
        assert!(sessions.removal_superseded(&book));
        // Undo delete run ends only the deletion's result: the run file returns, and the
        // removal's result shows again (review of PR 245, path 2).
        undo_last(&mut sessions);
        assert!(folder.path().join("run.json").exists());
        assert!(book.removed_event().is_some());
        assert!(!sessions.removal_superseded(&book));
        // Undo on Timeline ends the removal, and the plan sees the edit.
        delete(&mut sessions, &book, Some(run));
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        sessions.end_plan_results_after_edits(&book);
        assert!(!sessions.removal_superseded(&book));
        // Removing the same event again is a new step: its result shows (path 1).
        book.remove(&first);
        assert!(
            !sessions.removal_superseded(&book),
            "a new removal of the same event keeps its own result"
        );
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        book.remove(&second);
        assert!(!sessions.removal_superseded(&book));
        // Re-check of PR 245: with a note open, Timeline's Undo remove and a new removal of the
        // same event both happen before the plan draws again. The note and the events then
        // equal the plan's witness, so its cleanup keeps the deletion result; the new removal
        // still shows its message and Undo remove, because it is a different action.
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        let note = folder.path().join("note.md");
        fs::write(&note, "## What happened\n\nThe bridge held.\n").unwrap();
        sessions.draft = Some(Draft::without_id(&note).unwrap());
        book.remove(&first);
        delete(&mut sessions, &book, Some(run));
        assert!(sessions.removal_superseded(&book));
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        book.remove(&first);
        sessions.end_plan_results_after_edits(&book);
        assert!(
            sessions.plan_mark(PlanKind::DeletedRun).is_some(),
            "the plan's cleanup sees no edit, so the deletion result stays"
        );
        assert!(book.removed().is_some());
        assert!(
            !sessions.removal_superseded(&book),
            "the new removal of the same event shows its message and Undo remove"
        );
        // M-N1.2: A, a deletion, undone by its line; B, a new deletion; a press left over on
        // A's line reaches nothing, and B's line puts B's run back.
        let run_file = folder.path().join("run.json");
        undo_last(&mut sessions);
        delete(&mut sessions, &book, Some(run));
        let (a, a_again) = (ticket(&sessions), ticket(&sessions));
        undo(&mut sessions, a);
        assert!(run_file.exists(), "A's line puts A's run back");
        delete(&mut sessions, &book, Some(run));
        undo(&mut sessions, a_again);
        assert!(
            !run_file.exists() && sessions.plan_mark(PlanKind::DeletedRun).is_some(),
            "a press on A's line leaves B alone"
        );
        let b = ticket(&sessions);
        undo(&mut sessions, b);
        assert!(run_file.exists(), "B's line puts B's run back");
        // Review A item 3: a deletion in folder A, then the session folder changes to B and
        // another note opens there. The edit ends the deletion as folder A's result, so back in
        // A no Undo delete comes back.
        delete(&mut sessions, &book, Some(run));
        let a = sessions.folder.clone();
        sessions.folder = Some(folder.path().join("B"));
        sessions.draft = None;
        sessions.end_plan_results_after_edits(&book);
        sessions.folder = a;
        assert!(
            sessions.plan_mark(PlanKind::DeletedRun).is_none(),
            "A's deletion result ended with A's edit"
        );
        // Review of PR 629 (P2): a campaign switch ends the old campaign's entries, whatever
        // folder the new campaign has.
        delete(&mut sessions, &book, Some(run));
        assert!(!sessions.plan_marks.is_empty());
        sessions.open_campaign(None);
        assert!(
            sessions.plan_marks.is_empty(),
            "the old campaign's plan results end with the switch"
        );
    }

    #[test]
    fn t11_10_a_planned_result_goes_before_the_first_fight_still_to_come() {
        let session = Uuid::from_u128(7);
        let fights = [
            planned_fight("Wolf Pack", "Encounters/Wolf Pack.md"),
            planned_fight("Bridge Ambush", "Encounters/Bridge Ambush.md"),
        ];
        let names = targets(&fights, &[]);
        let runs = SavedRuns::none();
        let body = "# The Crossing\n\n## Plan for tonight\n\n- [[Wolf Pack]]\n- [[Bridge Ambush]]\n\n## What happened\n\n[[Wolf Pack]] came.\n";
        let mut book = Book::default();
        let played = book.add(Kind::Encounter, Some(session));
        let event = book
            .events_mut()
            .iter_mut()
            .find(|event| event.id == played)
            .unwrap();
        event.title = "Wolf Pack".into();
        event.run = Some(Uuid::from_u128(8));
        // The first Wolf Pack was played, so Bridge Ambush is the first line to come.
        let after = plan_first(
            body,
            "- [[Wolf Pack]]",
            book.events(),
            Some(session),
            &names,
            runs,
        )
        .unwrap();
        assert_eq!(
            after,
            body.replace(
                "- [[Bridge Ambush]]",
                "- [[Wolf Pack]]\n- [[Bridge Ambush]]"
            )
        );
        let to_come: Vec<&str> = plan_links(&after, book.events(), Some(session), &names, runs)
            .into_iter()
            .filter(|(_, _, waiting)| *waiting)
            .map(|(_, fight, _)| names.file(fight).0)
            .collect();
        assert_eq!(
            to_come,
            ["Wolf Pack", "Bridge Ambush"],
            "the new fight is the next row"
        );
        // W5-D1: planned from the day-two check of tonight's journey, the line carries the
        // journey and the check, and Remove from plan takes the line.
        book.add(Kind::Day, Some(session));
        let road = book.add(Kind::Travel, Some(session));
        let travel = book.event_mut(&road).unwrap();
        travel.title = "Road to the ford".into();
        travel.duration = "2 days".into();
        travel.checks = vec![timeline::Check::new(
            24,
            "16 · [[Wolf Pack]] pick up the trail.".into(),
        )];
        let chosen = checks::Planned {
            name: "Wolf Pack".into(),
            check: ("Check at 24h".into(), travel.checks[0].words.clone()),
        };
        let line = road_plan_line(&book, &road, &chosen);
        assert!(
            line.starts_with("- [[Wolf Pack]] <!-- splat:check journey="),
            "{line}"
        );
        let marked = plan_first(body, &line, book.events(), Some(session), &names, runs).unwrap();
        assert_eq!(unlink_planned_fight(&marked, "Wolf Pack", 1), body);
        // With every fight played, the line goes at the plan's end, before the next heading.
        let all = book.add(Kind::Encounter, Some(session));
        let event = book
            .events_mut()
            .iter_mut()
            .find(|event| event.id == all)
            .unwrap();
        event.title = "Bridge Ambush".into();
        event.run = Some(Uuid::from_u128(9));
        let after = plan_first(
            body,
            "- [[Wolf Pack]]",
            book.events(),
            Some(session),
            &names,
            runs,
        )
        .unwrap();
        assert_eq!(
            after,
            body.replace(
                "- [[Bridge Ambush]]\n",
                "- [[Bridge Ambush]]\n- [[Wolf Pack]]\n"
            )
        );
        // A code block above the plan that is not closed: read back, the line would be code.
        assert_eq!(
            plan_first(
                "## Recap of last time\n\n```\nsignal\n\n## Plan for tonight\n\n- [[Bridge]]\n",
                "- [[Wolf Pack]]",
                book.events(),
                Some(session),
                &names,
                runs,
            )
            .map_err(|why| why.in_code),
            Err(true),
            "a plan line in a code block is refused"
        );
        // A note with no plan section (the Short notes template) gets one, as a scene does: the
        // fight is a row of the plan.
        let tarn = targets(&[planned_fight("Tarn", "Tarn.md")], &[]);
        let short = crate::sessions::BUILT_IN_TEMPLATES[1].1;
        let planned = plan_first(short, "- [[Tarn]]", &[], None, &tarn, runs).unwrap();
        let rows = plan_links(&planned, &[], None, &tarn, runs);
        assert!(
            rows.len() == 1 && rows[0].2,
            "a fight planned with no plan section is in the plan: {planned}"
        );
        // Row 123, point 3: the plan's rows (`PlanModel`) and the offer's and the write's reader
        // (`plan_links`, through `JourneyPlan::read`) read one plan alike: a duplicate, a link
        // with other words, a done task and a struck-out line.
        let odd = "## Plan for tonight\n\n- [[Wolf Pack]]\n- [[wolf pack|the wolves]] again\n- [x] [[Bridge Ambush]]\n- ~~[[Shrine]]~~\n- [ ] Warn [[Hobb]] of the [[Shrine]]\n- [ ] Scout the [[Shrine]] first\n\n## After\n\n[[Shrine]]\n";
        let fights = [
            planned_fight("Wolf Pack", "Encounters/Wolf Pack.md"),
            planned_fight("Bridge Ambush", "Encounters/Bridge Ambush.md"),
            planned_fight("Shrine", "Encounters/Shrine.md"),
        ];
        let names = targets(&fights, &[]);
        let rows: Vec<String> = PlanModel::build(odd, &fights, &[], None)
            .lines
            .iter()
            .flat_map(|line| match line {
                ModelLine::Fights(links) => links
                    .iter()
                    .map(|(_, found)| names.file(*found.one().unwrap()).0.to_owned())
                    .collect(),
                ModelLine::Scene(_) => Vec::new(),
            })
            .collect();
        let read: Vec<String> = plan_links(odd, &[], Some(session), &names, runs)
            .into_iter()
            .map(|(_, fight, _)| names.file(fight).0.to_owned())
            .collect();
        assert_eq!(rows, read, "one reading of the plan's links");
        assert_eq!(rows, ["Wolf Pack", "Wolf Pack", "Bridge Ambush", "Shrine"]);
        // A scene whose words link a fight stays a scene row, with its box, also when the
        // fight is its only link.
        assert_eq!(
            PlanModel::build(odd, &fights, &[], None).scene_lines(),
            [
                "- [ ] Warn [[Hobb]] of the [[Shrine]]",
                "- [ ] Scout the [[Shrine]] first"
            ]
        );
        // A fight linked by its path (as the link picker writes one that its name cannot make
        // sure of) is the fight's line too, not a scene.
        let by_path = "## Plan for tonight\n\n- [ ] [[Encounters/Bridge Ambush|the bridge]] Bring silver.\n- [ ] [[encounters/shrine.md]]\n";
        assert!(
            PlanModel::build(by_path, &fights, &[], None)
                .scene_lines()
                .is_empty(),
            "a link by the fight's path is a fight line"
        );
        let mut north = planned_fight("Bridge Ambush", "Encounters/North/Ford.md");
        north.id = Uuid::from_u128(77);
        let mut south = planned_fight("Bridge Ambush", "Encounters/South/Ford.md");
        south.id = Uuid::from_u128(78);
        let twins = [south, north];
        let paths = format!(
            "## Plan for tonight\n\n- [ ] [[Encounters/North/Ford|the bridge]]\n- [[Encounters/South/Ford.md|at dawn]]\n- [[{}|old title]]\n",
            twins[1].id
        );
        let plan = Plan {
            targets: targets(&twins, &[]),
            fights: &twins,
            ..Plan::empty(crate::design::memo::Revised::new(()).revision())
        };
        let rows = PlanProjection::build(
            plan.fights_revision,
            Arc::new(PlanModel::build(&paths, &twins, &[], None)),
            (&paths, &crate::sessions::headings(&paths), &[]),
            &Book::default(),
            Some(session),
            &plan,
        );
        assert_eq!(
            rows.planned
                .iter()
                .map(|row| row.found.one().copied())
                .collect::<Vec<_>>(),
            [1, 0, 1].map(|i| Some(Target::Fight(i))),
            "each path and ID gives the intended fight row"
        );
        let saved = SavedRuns::new(vec![crate::encounter_run::SavedRunInfo {
            id: Some(Uuid::from_u128(8)),
            source: Some(twins[1].id),
            ..crate::encounter_run::SavedRunInfo::fixture(
                "run.json",
                "Wolf Pack",
                crate::encounter_run::Standing::Ended,
            )
        }]);
        let remaining = plan_links(&paths, book.events(), Some(session), &plan.targets, &saved);
        assert_eq!(
            remaining
                .into_iter()
                .map(|(_, target, waiting)| (target, waiting))
                .collect::<Vec<_>>(),
            [
                (Target::Fight(1), false),
                (Target::Fight(0), true),
                (Target::Fight(1), true)
            ],
            "a renamed fight takes only its first occurrence"
        );
        let mut badge = splat_session_records::encounters::PlannedIn::default();
        badge.put(
            session,
            4,
            vec![splat_session_records::encounters::PlanForm::Links(vec![
                twins[1].id.to_string(),
            ])]
            .into(),
        );
        assert_eq!(
            badge
                .words_of(twins[1].id, &twins[1].name, &twins[1].path, &plan.targets)
                .as_deref(),
            Some("Planned in Session 4")
        );

        let offer = JourneyPlan::read(odd, &[], Some(session), &names, runs);
        assert_eq!(offer.get("SHRINE"), Some(true));
        assert_eq!(offer.get("Ravens"), None);
        // A group link in a code block is the DM's example: the group is not to come.
        let group = |name: &str| {
            Arc::new(crate::encounter_run::RunGroup::empty(
                Uuid::new_v4(),
                format!("Groups/{name}.md"),
                name.into(),
            ))
        };
        let names = targets(&fights, &[group("Ash Pack")]);
        let fenced = "## Plan for tonight\n\n```\n[[Ash Pack]]\n```\n";
        let offer = JourneyPlan::read(fenced, &[], Some(session), &names, runs);
        assert_eq!(
            offer.get("Ash Pack"),
            Some(false),
            "a group link in a code block is not to come"
        );
        let linked = JourneyPlan::read(
            &fenced.replace("```\n", ""),
            &[],
            Some(session),
            &names,
            runs,
        );
        assert_eq!(linked.get("Ash Pack"), Some(true));
        // The plan, the check result and Remove read the same name as a note link.
        let words = "## Plan for tonight\n\n- [ ] [[élan|Ambush]]\n- [[île]]\n";
        let fights = [planned_fight("Élan", "Encounters/Élan.md")];
        let plan = PlanModel::build(words, &fights, &[], None);
        let offer = JourneyPlan::read(
            words,
            &[],
            Some(session),
            &targets(&fights, &[group("Île")]),
            runs,
        );
        let mut left = words.to_owned();
        unlink_group(&mut left, "Île");
        assert_eq!(
            (
                plan.scene_lines().len(),
                plan_links(words, &[], Some(session), &targets(&fights, &[]), runs).len(),
                offer.get("élan"),
                offer.get("ÎLE"),
                left.as_str(),
            ),
            (
                0,
                1,
                Some(true),
                Some(true),
                "## Plan for tonight\n\n- [ ] [[élan|Ambush]]\n"
            ),
            "a change of case keeps the same fight and group"
        );
    }

    /// Row 123, R26 and points 1 to 3, 5: Timeline's `Plan “<name>”` for a journey of session B
    /// while session A is open on the Sessions page. A keeps its selection, draft, unsent Scene
    /// words, scene Undo and open event; B's note gets the line; the result and Undo are B's.
    #[test]
    fn row_123_timeline_plans_into_another_session_and_leaves_the_open_one() {
        let dir = tempfile::tempdir().unwrap();
        let new_note = |number, title| {
            plan_note(
                dir.path(),
                number,
                title,
                "2026-11-14",
                "## Plan for tonight\n",
            )
        };
        let b_note = new_note(1, "Road");
        let a_note = new_note(2, "Keep");
        let (a, b) = (a_note.id, b_note.id);
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let road = book.add(Kind::Travel, Some(b));
        let journey = book.event_mut(&road).unwrap();
        journey.duration = "1 day".into();
        journey.checks = vec![timeline::Check::new(
            0,
            "19 · [[Shrine of Cinders]] and [[Bridge Ambush]] wait.".into(),
        )];
        let check = (
            journey.checks[0].label.clone(),
            journey.checks[0].words.clone(),
        );
        let names = PlanNames {
            revision: Some(Uuid::from_u128(1)),
            targets: targets(
                &[
                    planned_fight("Shrine of Cinders", "Encounters/Shrine of Cinders.md"),
                    planned_fight("Bridge Ambush", "Encounters/Bridge Ambush.md"),
                ],
                &[],
            ),
            ..Default::default()
        };
        let by_path = "## Plan for tonight\n\n- [[Encounters/Bridge Ambush.md|the bridge]]\n";
        assert_eq!(
            JourneyPlan::read(by_path, &[], Some(b), &names.targets, &names.saved_runs)
                .get("Bridge Ambush"),
            Some(true),
            "Timeline sees the fight already in the plan"
        );
        let chosen = |name: &str| checks::Planned {
            name: name.into(),
            check: check.clone(),
        };
        let campaign =
            |name: &str| crate::persistence::Campaign::local(Uuid::new_v4(), name, dir.path());
        let mut sessions = Sessions {
            campaign: Some(campaign("Marches")),
            selected: Some(a),
            notes: crate::design::memo::Revised::new(vec![a_note.clone(), b_note.clone()]),
            draft: Some(Draft::open(&a_note.path, a_note.id).unwrap()),
            open_event: Some("an event of A".into()),
            last_check: Some(DiskLook::after(None, 0.0)),
            ..Sessions::default()
        };
        // A's scene Undo, and unsent Scene words.
        let scene = sessions
            .draft
            .as_mut()
            .unwrap()
            .apply(a, Apply::Now, |words| {
                Some(format!("{words}- [ ] Watch the ford\n"))
            })
            .unwrap();
        Sessions::mark_plan(
            &mut sessions.plan_marks,
            sessions.folder.as_deref(),
            Held::SceneAdded {
                undo: scene.clone(),
                words: "Watch the ford".into(),
                from_field: true,
            },
        );
        sessions.scene_drafts.open(a);
        sessions.scene_drafts.set_words("Unsent scene".into());
        let a_words = sessions.draft.as_ref().unwrap().body.as_str().to_owned();
        let b_file = |shrine: usize| {
            let text = fs::read_to_string(&b_note.path).unwrap();
            assert_eq!(
                text.matches("[[Shrine of Cinders]]").count(),
                shrine,
                "{text}"
            );
            text
        };
        assert_eq!(
            sessions
                .journey_plan(&book, &road, &names)
                .get("Shrine of Cinders"),
            Some(false)
        );
        // Point 1: the press writes B's note, and A is as it was.
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        b_file(1);
        assert_eq!(sessions.selected, Some(a));
        assert_eq!(sessions.draft.as_ref().unwrap().path, a_note.path);
        assert_eq!(sessions.draft.as_ref().unwrap().body.as_str(), a_words);
        assert!(
            matches!(
                sessions.plan_mark(PlanKind::SceneAdded),
                Some(Held::SceneAdded { undo, .. }) if *undo == scene
            ),
            "A's scene Undo stays"
        );
        assert_eq!(sessions.scene_drafts.line(), Some((a, "Unsent scene")));
        assert_eq!(sessions.open_event.as_deref(), Some("an event of A"));
        assert_eq!(
            sessions
                .journey_plan(&book, &road, &names)
                .get("Shrine of Cinders"),
            Some(true)
        );
        assert!(sessions.planned_live(), "the result is B's, and holds");
        // An unrelated act on A leaves B's result; Undo takes back only B's line.
        sessions
            .draft
            .as_mut()
            .unwrap()
            .apply(a, Apply::Now, |words| Some(format!("{words}More.\n")))
            .unwrap();
        assert!(sessions.planned_live());
        assert_eq!(sessions.try_plan_undo(), None);
        b_file(0);
        assert!(sessions.draft.as_ref().unwrap().body.ends_with("More.\n"));
        assert!(sessions.plan_mark(PlanKind::SceneAdded).is_some());
        // Plan while B is selected and still holds a typed line. Undo on Timeline with A selected.
        sessions.select(Some(b));
        let draft = sessions.draft.as_mut().unwrap();
        draft
            .body
            .own(|body| body.push_str("The sand ferry is late.\n"));
        draft.edited();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert!(b_file(1).contains("The sand ferry is late."));
        sessions.select(Some(a));
        assert_eq!(sessions.try_plan_undo(), None);
        assert!(
            b_file(0).contains("The sand ferry is late."),
            "a closed note keeps its saved typing"
        );

        // Point 2: an edit outside Splat with the file's time kept is seen at the next disk check.
        let modified = fs::metadata(&b_note.path).unwrap().modified().unwrap();
        let edit_keeping_time = |text: String| {
            fs::write(&b_note.path, text).unwrap();
            fs::File::options()
                .write(true)
                .open(&b_note.path)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        };
        let text = b_file(0);
        edit_keeping_time(text.replace(
            "## Plan for tonight\n",
            "## Plan for tonight\n- [[Shrine of Cinders]]\n",
        ));
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        assert_eq!(
            sessions
                .journey_plan(&book, &road, &names)
                .get("Shrine of Cinders"),
            Some(true),
            "an outside edit with the same file time changes the offer"
        );
        edit_keeping_time(text.clone());
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        assert_eq!(
            sessions
                .journey_plan(&book, &road, &names)
                .get("Shrine of Cinders"),
            Some(false)
        );
        // Point 3: a line for Bridge Ambush, then Shrine of Cinders added outside before the
        // press that the offer still shows: no second line, and Bridge Ambush's Undo stays.
        sessions
            .plan_from_timeline(&book, &road, &chosen("Bridge Ambush"), &names)
            .unwrap();
        let with_bridge = b_file(0);
        fs::write(
            &b_note.path,
            with_bridge.replace(
                "## Plan for tonight\n",
                "## Plan for tonight\n- [[Shrine of Cinders]]\n",
            ),
        )
        .unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        b_file(1);
        assert_eq!(
            sessions.planned_fight().as_deref(),
            Some("Bridge Ambush"),
            "the earlier Undo stays"
        );
        // Point 5: B changed on disk; the failed Undo names its journey.
        let changed = b_file(1).replace("[[Shrine of Cinders]]", "[[Shrine of Cinders]] (moved)");
        fs::write(&b_note.path, changed).unwrap();
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        let words = sessions.try_plan_undo().expect("the Undo is refused");
        assert_eq!(
            words,
            "The plan line for Bridge Ambush was not removed from Session 1: Road. The session \
             note changed on disk. Open that session’s notes and remove the plan line there."
        );
        // Review 3, point 4: the answer stays while its journey stands, also after the change
        // that caused it is seen; it ends with its journey.
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        sessions.follow_plan_line();
        sessions.end_plan_answers_of_lost_journeys(&book);
        assert_eq!(
            sessions.plan_line_refusal().as_deref(),
            Some(words.as_str())
        );
        let mut gone = Book::default();
        gone.touch();
        sessions.end_plan_answers_of_lost_journeys(&gone);
        assert_eq!(
            sessions.plan_line_refusal(),
            None,
            "it ends with its journey"
        );
        assert!(
            !sessions.planned_live(),
            "with it, the result whose Undo waits"
        );
        // Review 3, point 3: a folder that cannot take a replacement file. A failed save leaves
        // the offer at Plan; a failed Undo leaves it at In the plan.
        fs::write(&b_note.path, &text).unwrap();
        let read_only = |only: bool| {
            use std::os::unix::fs::PermissionsExt;
            let mode = if only { 0o555 } else { 0o755 };
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
        };
        read_only(true);
        let refused =
            sessions.plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names);
        read_only(false);
        assert!(
            refused
                .as_ref()
                .is_err_and(|words| words.starts_with("Plan line not added. ")),
            "{refused:?}"
        );
        b_file(0);
        assert_eq!(
            sessions
                .journey_plan(&book, &road, &names)
                .get("Shrine of Cinders"),
            Some(false),
            "unsaved words are not taken for saved ones"
        );
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        read_only(true);
        let failed = sessions.try_plan_undo();
        read_only(false);
        // E2, R45 (c): B is not selected; its draft of its own was dropped, so the line is still
        // in the file. The answer says so, in the error tone, with its one step, by hand.
        assert_eq!(
            failed.as_deref(),
            Some(
                "The plan line for Shrine of Cinders was not removed from Session 1: Road. The \
                 session note could not be saved. Open that session’s notes and remove the plan \
                 line there."
            )
        );
        assert_eq!(sessions.plan_line_tone(Some(b)), Some(Tone::Error), "R41");
        assert_eq!(sessions.selected, Some(a), "R26: B is not selected");
        b_file(1);
        assert_eq!(
            sessions
                .journey_plan(&book, &road, &names)
                .get("Shrine of Cinders"),
            Some(true),
            "the line that stays in the file is in the plan"
        );
        assert_eq!(
            sessions.try_plan_undo(),
            failed,
            "R45: no Undo again; the press does nothing"
        );
        b_file(1);
        // Review 4: the plan's own `Undo add plan line`, with the journey's block closed, fails;
        // the plan's footer says why while the journey stands, and the fault ends with it.
        fs::write(&b_note.path, &text).unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert_ne!(sessions.open_event.as_deref(), Some(road.as_str()));
        read_only(true);
        let said = sessions.try_plan_undo();
        read_only(false);
        assert!(
            said.as_deref()
                .is_some_and(|words| words.starts_with("The plan line for Shrine of Cinders ")),
            "{said:?}"
        );
        let without: Vec<_> = book
            .events()
            .iter()
            .filter(|event| event.id != road)
            .cloned()
            .collect();
        let mut without_book = Book::default();
        *without_book.events_mut() = without;
        without_book.touch();
        sessions.end_plan_answers_of_lost_journeys(&without_book);
        assert_eq!(sessions.plan_line_refusal(), None, "J left");
        // Review 3, point 2: B open with unsaved words, its file renamed outside; the scan
        // finds the new file. The act is refused, and nothing writes either file.
        fs::write(&b_note.path, &text).unwrap();
        sessions.select(Some(b));
        sessions
            .draft
            .as_mut()
            .unwrap()
            .body
            .own(|body| body.push_str("Typed, not saved.\n"));
        sessions.draft.as_mut().unwrap().edited();
        let moved = dir.path().join("Moved road.md");
        fs::rename(&b_note.path, &moved).unwrap();
        sessions.notes.revise(|notes| {
            notes[1].path = moved.clone();
            crate::design::memo::Changed::Yes
        });
        let refused =
            sessions.plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names);
        assert!(
            refused
                .as_ref()
                .is_err_and(|words| words.starts_with("Plan line not added. Session 1")),
            "{refused:?}"
        );
        assert_eq!(
            fs::read_to_string(&moved).unwrap(),
            text,
            "no second writer"
        );
        assert!(!b_note.path.exists());
        fs::rename(&moved, &b_note.path).unwrap();
        sessions.notes.revise(|notes| {
            notes[1].path = b_note.path.clone();
            crate::design::memo::Changed::Yes
        });
        sessions.draft = None;
        sessions.select(Some(a));
        // Final review point 1: B open, its plan line's save fails (the Undo waits in the
        // draft); write access comes back; selecting A saves B's draft with the line. Undo then
        // takes the line out of the file.
        fs::write(&b_note.path, &text).unwrap();
        sessions.select(Some(b));
        read_only(true);
        let unsaved =
            sessions.plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names);
        read_only(false);
        assert!(unsaved.is_err(), "{unsaved:?}");
        b_file(0);
        sessions.select(Some(a));
        b_file(1);
        assert_eq!(sessions.try_plan_undo(), None);
        b_file(0);
        // Final review point 2: planned for the journey in B while A is open. Wherever the
        // journey goes, A's plan shows neither B's result nor its Undo; B's keeps them, and B's
        // note keeps its line.
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert!(!sessions.plan_line_shown_in(Some(a)), "not in A's plan");
        assert!(sessions.plan_line_shown_in(Some(b)));
        b_file(1);
        // Final review point 4: a quiet frame checks no words.
        let checks = || timeline::page::PLAN_LINE_CHECKS.get();
        sessions.plan_line_shown_in(Some(b));
        let before = checks();
        for _ in 0..3 {
            assert!(sessions.plan_line_shown_in(Some(b)));
        }
        assert_eq!(checks(), before, "the result's validity is cached");
        sessions.travel.planned = design::Results::new();
        // The open session is the journey's: the act goes through its draft, as on the plan.
        fs::write(&b_note.path, &text).unwrap();
        sessions.select(Some(b));
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap_or_else(|fault| panic!("{fault}"));
        assert!(
            sessions
                .draft
                .as_ref()
                .unwrap()
                .body
                .contains("[[Shrine of Cinders]]")
                && sessions.planned_live()
        );
        b_file(1);
        // Final review, last point: with only the Note tab shown (no view of the result drawn),
        // the DM types a letter, it saves, they delete it, it saves. Each frame's `poll` meets
        // the edit: the result ends, and the restored words do not bring it back to either
        // reader.
        let home_campaign = sessions.campaign.clone();
        let frame = |sessions: &mut Sessions| {
            sessions.last_scan = Some(crate::frame_clock::now());
            sessions.poll(
                &crate::state_context::StateContext::new(),
                home_campaign.as_ref(),
                &mut Book::default(),
            );
        };
        frame(&mut sessions);
        assert!(!sessions.travel.planned.is_empty());
        let restored = sessions.draft.as_ref().unwrap().body.as_str().to_owned();
        for words in [format!("{restored}x"), restored.clone()] {
            let draft = sessions.draft.as_mut().unwrap();
            let _ = draft.body.own(|body| body.replace(words));
            draft.edited();
            frame(&mut sessions);
            sessions.draft.as_mut().unwrap().save();
            frame(&mut sessions);
        }
        assert_eq!(sessions.draft.as_ref().unwrap().body.as_str(), restored);
        assert!(
            !sessions.plan_line_shown_in(Some(b)),
            "the plan offers no result"
        );
        // Timeline's footer (`plan_line_result`) shows the result only while this holds.
        assert!(!sessions.planned_live(), "Timeline offers no result");
        assert_eq!(sessions.try_plan_undo(), None, "no Undo");
        b_file(1);
        // Review 3, point 1: another campaign ends the result, and its Undo reaches no note.
        // A live result first (the edit cycle above ended the last one).
        sessions.select(Some(a));
        fs::write(&b_note.path, &text).unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert!(sessions.planned_live(), "a live result before the change");
        sessions.campaign = Some(campaign("Other"));
        assert!(!sessions.planned_live(), "another campaign ends it");
        assert_eq!(sessions.try_plan_undo(), None);
        b_file(1);
        // So does the session's note leaving the folder.
        sessions.campaign = Some(campaign("Marches"));
        sessions.travel.planned = design::Results::new();
        sessions.select(Some(a));
        fs::write(&b_note.path, &text).unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert!(sessions.planned_live());
        sessions.notes.revise(|notes| {
            notes.retain(|note| note.id != b);
            crate::design::memo::Changed::Yes
        });
        sessions.notes_revision += 1;
        assert!(!sessions.planned_live());
        assert_eq!(sessions.try_plan_undo(), None);
        b_file(1);
        // Final review point 3: the campaign-change event itself ends the result: A, then B,
        // then A again, with no read of the result between.
        sessions.notes = crate::design::memo::Revised::new(vec![a_note.clone(), b_note.clone()]);
        sessions.notes_revision += 1;
        fs::write(&b_note.path, &text).unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert!(sessions.planned_live());
        let home = sessions.campaign.clone().unwrap();
        sessions.open_campaign(Some(&campaign("Other")));
        sessions.open_campaign(Some(&home));
        sessions.notes = crate::design::memo::Revised::new(vec![a_note.clone(), b_note.clone()]);
        sessions.notes_revision += 1;
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        assert!(!sessions.planned_live(), "the result ended at the change");
        assert_eq!(sessions.try_plan_undo(), None);
        b_file(1);
        // E1: a refused Undo is owned by its note and journey. A's (B's note, the road) stays
        // through an act on another note's line, failed or successful, and both readers show
        // what is theirs; Undo of A after its source is restored takes A's words and data back
        // together, and the other line stays.
        let keep = book.add(Kind::Travel, Some(a));
        let road_checks = book.event_mut(&road).unwrap().checks.clone();
        book.event_mut(&keep).unwrap().checks = road_checks;
        let a_file = || fs::read_to_string(&a_note.path).unwrap();
        fs::write(&b_note.path, &text).unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        let as_left = b_file(1);
        fs::write(&b_note.path, format!("{as_left}Outside.\n")).unwrap();
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        let refused = sessions.try_plan_undo_for(Some(b)).expect("A is refused");
        let before = a_file();
        read_only(true);
        let failed =
            sessions.plan_from_timeline(&book, &keep, &chosen("Shrine of Cinders"), &names);
        read_only(false);
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(a_file(), before);
        assert_eq!(
            sessions.plan_line_refusal_for(Some(b)).as_deref(),
            Some(refused.as_str()),
            "a failed act on another line keeps A's answer"
        );
        sessions
            .plan_from_timeline(&book, &keep, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        assert!(a_file().contains("[[Shrine of Cinders]]"));
        assert_eq!(
            sessions.plan_line_refusal_for(Some(b)).as_deref(),
            Some(refused.as_str()),
            "a successful act on another line keeps A's answer"
        );
        assert!(sessions.plan_line_shown_in(Some(a)) && sessions.plan_line_shown_in(Some(b)));
        // R45 (a): A's refused line offers no Undo again; a press writes nothing.
        let outside = fs::read_to_string(&b_note.path).unwrap();
        assert_eq!(
            sessions.try_plan_undo_for(Some(b)).as_deref(),
            Some(refused.as_str())
        );
        assert_eq!(fs::read_to_string(&b_note.path).unwrap(), outside);
        // N1: the same fight in two sessions: Timeline's two lines and their Undos name their
        // sessions.
        let painted = |sessions: &mut Sessions| -> Vec<(String, String)> {
            let campaign = sessions.campaign.as_ref().map(|campaign| campaign.id);
            sessions
                .travel
                .planned
                .newest_first(&campaign)
                .map(|shown| {
                    let (words, step) = plan_line_words(shown.value(), true);
                    (words.to_string(), step.label())
                })
                .collect()
        };
        let labels = painted(&mut sessions);
        assert_eq!(
            labels,
            [
                (
                    "“Shrine of Cinders” is in the plan of Session 2: Keep.".to_owned(),
                    "Undo add plan line for Shrine of Cinders in Session 2: Keep".to_owned()
                ),
                (
                    "“Shrine of Cinders” is in the plan of Session 1: Road.".to_owned(),
                    "Undo add plan line for Shrine of Cinders in Session 1: Road".to_owned()
                ),
            ]
        );
        // E5: with a refused answer kept, an unchanged frame looks up no owner and walks no
        // entry.
        let scans = || PLAN_OWNER_SCANS.get();
        let walks = || PLAN_FOLLOW_WALKS.get();
        sessions.follow_plan_line();
        sessions.end_plan_answers_of_lost_journeys(&book);
        let (still, walked) = (scans(), walks());
        for _ in 0..3 {
            sessions.follow_plan_line();
            sessions.end_plan_answers_of_lost_journeys(&book);
        }
        assert_eq!(scans(), still, "no owner scan on an unchanged frame");
        assert_eq!(
            walks(),
            walked,
            "no walk of the entries on an unchanged frame"
        );
        // R45 (e): both readers' lines, made on unchanged frames, walk no entry either; the
        // refused line offers no Undo, the other line does.
        let draw = |sessions: &mut Sessions| {
            let frame = PaneFrame::new();
            let timeline = sessions.plan_line_kept(&frame, &frame, None, ());
            let plan = sessions.plan_line_kept(&frame, &frame, Some(Some(b)), ());
            assert_eq!((timeline.len(), plan.len()), (2, 1));
        };
        draw(&mut sessions);
        let walked = walks();
        for _ in 0..3 {
            draw(&mut sessions);
        }
        assert_eq!(
            walks(),
            walked,
            "no walk of the entries on an unchanged frame"
        );
        // R45 (a): the DM removes A's line by hand, as the answer asks: when A's note no longer
        // holds the line, A's answer ends. The other line stays.
        let by_hand: String = outside
            .lines()
            .filter(|line| !line.contains("[[Shrine of Cinders]]"))
            .map(|line| format!("{line}\n"))
            .collect();
        fs::write(&b_note.path, &by_hand).unwrap();
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        sessions.follow_plan_line();
        assert_eq!(
            sessions.plan_line_refusal_for(Some(b)),
            None,
            "the line is gone: it ends"
        );
        assert!(!sessions.plan_line_shown_in(Some(b)));
        assert!(
            a_file().contains("[[Shrine of Cinders]]"),
            "the other line's data stays"
        );
        assert!(sessions.plan_line_shown_in(Some(a)), "and its result");
        // E1: a refused answer is its note's: a rename of the note's file inside its folder,
        // found by a listing, keeps it (R45: its Undo is never offered again, so no file is
        // followed); an unrelated dirty draft stays as it was.
        fs::write(&b_note.path, &text).unwrap();
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        let as_left = b_file(1);
        fs::write(&b_note.path, format!("{as_left}Outside.\n")).unwrap();
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        let refused = sessions.try_plan_undo_for(Some(b)).expect("refused");
        sessions.select(Some(a));
        let dirty = format!(
            "{}Typed, not saved.\n",
            sessions.draft.as_ref().unwrap().body
        );
        let _ = sessions
            .draft
            .as_mut()
            .unwrap()
            .body
            .own(|body| body.replace(dirty.clone()));
        sessions.draft.as_mut().unwrap().edited();
        let renamed = dir.path().join("Renamed road.md");
        fs::rename(&b_note.path, &renamed).unwrap();
        sessions.notes.revise(|notes| {
            notes[1].path = renamed.clone();
            crate::design::memo::Changed::Yes
        });
        sessions.notes_revision += 1;
        assert_eq!(
            sessions.plan_line_refusal_for(Some(b)).as_deref(),
            Some(refused.as_str()),
            "the rename keeps A's answer"
        );
        assert_eq!(sessions.draft.as_ref().unwrap().body.as_str(), dirty);
        assert!(
            sessions.draft.as_ref().unwrap().unsaved(),
            "the dirty draft is not saved"
        );
        fs::rename(&renamed, &b_note.path).unwrap();
        sessions.notes.revise(|notes| {
            notes[1].path = b_note.path.clone();
            crate::design::memo::Changed::Yes
        });
        sessions.notes_revision += 1;
        let _ = sessions
            .draft
            .as_mut()
            .unwrap()
            .body
            .own(|body| body.replace(dirty.replace("Typed, not saved.\n", "")));
        sessions.draft.as_mut().unwrap().save();
        // E6 (R41): an unreadable file is an error, a missing one a warning, by one rule that
        // both readers' lines take (`Shown::outcome`). Each is a fresh plan line's first Undo.
        let fresh_line = |sessions: &mut Sessions| {
            fs::write(&b_note.path, &text).unwrap();
            sessions
                .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
                .unwrap();
        };
        fresh_line(&mut sessions);
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |mode| {
                fs::set_permissions(&b_note.path, fs::Permissions::from_mode(mode)).unwrap();
            };
            mode(0o000);
            let unreadable = sessions.try_plan_undo_for(Some(b));
            mode(0o644);
            assert!(
                unreadable
                    .as_deref()
                    .is_some_and(|words| words.contains("Splat cannot read the session note.")),
                "{unreadable:?}"
            );
            assert_eq!(sessions.plan_line_tone(Some(b)), Some(Tone::Error));
        }
        fresh_line(&mut sessions);
        let away = dir.path().join("Away.md");
        fs::rename(&b_note.path, &away).unwrap();
        let gone = sessions.try_plan_undo_for(Some(b));
        fs::rename(&away, &b_note.path).unwrap();
        assert!(
            gone.as_deref()
                .is_some_and(|words| words.contains("The session note is gone from its folder.")),
            "{gone:?}"
        );
        assert_eq!(sessions.plan_line_tone(Some(b)), Some(Tone::Warning));
        // R45 (b): B selected. Its plan line's Undo takes the line out of B's draft and is done,
        // also when the save then fails: that is B's own fault, which B's note warning says
        // (`Try to save again`), not a plan refusal. A's unrelated answer stays.
        let before_a = a_file();
        fs::write(&a_note.path, format!("{before_a}Outside A.\n")).unwrap();
        sessions.last_check = Some(DiskLook::after(sessions.last_check, 0.0));
        let a_refused = sessions.try_plan_undo_for(Some(a)).expect("A is refused");
        fs::write(&b_note.path, &text).unwrap();
        sessions.select(Some(b));
        sessions
            .plan_from_timeline(&book, &road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        b_file(1);
        read_only(true);
        let undone = sessions.try_plan_undo_for(Some(b));
        read_only(false);
        assert_eq!(undone, None, "no plan refusal");
        assert!(!sessions.plan_line_shown_in(Some(b)), "the Undo is done");
        assert!(
            !sessions
                .draft
                .as_ref()
                .unwrap()
                .body
                .contains("[[Shrine of Cinders]]"),
            "the draft holds the reversal"
        );
        assert!(
            matches!(
                sessions.draft.as_ref().unwrap().state,
                crate::sessions::DraftState::Failed(_)
            ),
            "the note's own warning says the save failed"
        );
        assert_eq!(
            sessions.plan_line_refusal_for(Some(a)).as_deref(),
            Some(a_refused.as_str()),
            "A's answer stays"
        );
        sessions.draft.as_mut().unwrap().save();
        b_file(0);
        // R45 (d): two lines that read alike (the same fight, sessions of one label, journeys of
        // one label): each entry keeps what tells it apart, made at its act, and their Undos
        // paint two different labels at a narrow footer.
        let twin = new_note(1, "Road");
        let twin_road = book.add(Kind::Travel, Some(twin.id));
        book.event_mut(&twin_road).unwrap().checks = book.event_mut(&road).unwrap().checks.clone();
        sessions.notes.revise(|notes| {
            notes.push(twin.clone());
            crate::design::memo::Changed::Yes
        });
        sessions.notes_revision += 1;
        sessions.select(Some(a));
        fs::write(&b_note.path, &text).unwrap();
        for journey in [&road, &twin_road] {
            sessions
                .plan_from_timeline(&book, journey, &chosen("Shrine of Cinders"), &names)
                .unwrap();
        }
        let campaign = sessions.campaign.as_ref().map(|campaign| campaign.id);
        let painted: Vec<String> = sessions
            .travel
            .planned
            .newest_first(&campaign)
            .filter(|shown| [b, twin.id].contains(&shown.value().note))
            .map(|shown| plan_line_words(shown.value(), true).1.label())
            .collect();
        assert_eq!(painted.len(), 2, "{painted:?}");
        assert_ne!(painted[0], painted[1], "{painted:?}");
        // Review N6: a third alike line, from a journey titled like another line's numbered
        // words (`Travel · 2`), gets words of its own; the kept lines keep theirs.
        let kept = |sessions: &Sessions, notes: &[Uuid]| -> Vec<Option<String>> {
            let campaign = sessions.campaign.as_ref().map(|campaign| campaign.id);
            sessions
                .travel
                .planned
                .newest_first(&campaign)
                .filter(|shown| notes.contains(&shown.value().note))
                .map(|shown| shown.value().apart.clone())
                .collect()
        };
        let before = kept(&sessions, &[b, twin.id]);
        let third = new_note(1, "Road");
        let third_road = book.add(Kind::Travel, Some(third.id));
        book.event_mut(&third_road).unwrap().checks = book.event_mut(&road).unwrap().checks.clone();
        book.event_mut(&third_road).unwrap().title = "Travel · 2".into();
        sessions.notes.revise(|notes| {
            notes.push(third.clone());
            crate::design::memo::Changed::Yes
        });
        sessions.notes_revision += 1;
        sessions
            .plan_from_timeline(&book, &third_road, &chosen("Shrine of Cinders"), &names)
            .unwrap();
        let all = kept(&sessions, &[b, twin.id, third.id]);
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(
            all[0].is_some() && !all[1..].contains(&all[0]),
            "the third line's words are its own: {all:?}"
        );
        assert_eq!(all[1..], before[..], "the kept lines keep their words");
        assert_eq!(
            told_apart(
                "Travel · 2",
                &[("Travel", 1, None), ("Travel", 2, Some("Travel · 2"))]
            ),
            (Some("Travel · 2 · 2".to_owned()), 2)
        );
    }

    /// Early review F1 of PR 444 (ruling L9): the Add result of a long rest names the fights
    /// that keep their saved HP. Its kept line follows the saved runs' facts by their own
    /// revision: the DM deletes the saved run (the book does not change), and the clause goes
    /// while the rest's result and its Undo stay; Undo of the deletion brings the clause back.
    /// The plan's acts and plain footer lines.
    #[test]
    fn long_rest_added_on_plan_restores_and_undo_removes_its_ruling() {
        use crate::design::memo::{Changed, Revised};
        use crate::encounter_run::{SavedRunInfo, Standing};
        use crate::sessions::page::gpui_facade::PlanAct;
        let (session, run) = (Uuid::new_v4(), Uuid::new_v4());
        let mut book = Book::default();
        book.add(Kind::Encounter, Some(session));
        book.events_mut()[0].title = "Bridge".into();
        book.events_mut()[0].run = Some(run);
        let saved = SavedRunInfo {
            id: Some(run),
            label: "Round 2".into(),
            ..SavedRunInfo::fixture("bridge-run.json", "Bridge", Standing::Unfinished)
        };
        let mut page = Sessions {
            selected: Some(session),
            ..Default::default()
        };
        let ctx = crate::state_context::StateContext::new();
        let mut runs = Revised::new(vec![saved.clone()]);
        // The app's frame: the owner update, then the plan's footer.
        let footer = |page: &mut Sessions, book: &mut Book, runs: &Revised<Vec<SavedRunInfo>>| {
            page.settle_timed(&ctx);
            with_bare_plan(runs, runs.revision(), None, |plan| {
                page.gv_plan_footer(&PaneFrame::new(), book, plan, None)
            })
        };
        let keeps = |lines: &[crate::sessions::page::gpui_facade::FooterLine]| {
            lines
                .iter()
                .any(|line| line.words.contains("Bridge keeps its saved HP."))
        };
        let rest_stands = |lines: &[crate::sessions::page::gpui_facade::FooterLine]| {
            lines.iter().any(|line| {
                line.words.contains("Added “Long rest”.")
                    && line
                        .undo
                        .as_ref()
                        .is_some_and(|undo| undo.label == "Undo add Long rest")
            })
        };
        let _ = footer(&mut page, &mut book, &runs);
        let id = book.add_long_rest(session);
        page.record_plan_add(&id, &mut book);
        let lines = footer(&mut page, &mut book, &runs);
        assert!(
            rest_stands(&lines) && keeps(&lines),
            "the rest's result names the fight that keeps its HP"
        );
        // No timer ends it: long after, the result and its Undo stand.
        crate::frame_clock::set(crate::frame_clock::now() + 10_000.0);
        assert!(
            rest_stands(&footer(&mut page, &mut book, &runs)),
            "the Add result's Undo stands until the next act"
        );
        let book_revision = book.revision();
        runs.revise(|runs| {
            runs.clear();
            Changed::Yes
        });
        let lines = footer(&mut page, &mut book, &runs);
        assert_eq!(
            book.revision(),
            book_revision,
            "deleting a saved run leaves the book as it was"
        );
        assert!(
            !keeps(&lines),
            "a deleted saved run keeps no HP: the clause goes"
        );
        assert!(
            rest_stands(&lines),
            "the unrelated deletion leaves the rest's result and its Undo"
        );
        runs.revise(|runs| {
            runs.push(saved.clone());
            Changed::Yes
        });
        let lines = footer(&mut page, &mut book, &runs);
        assert_eq!(book.revision(), book_revision);
        assert!(
            keeps(&lines) && rest_stands(&lines),
            "Undo of the deletion brings the clause back"
        );
        // The result is the rest's, not the page's: leaving the page, or another session and
        // back, keeps it.
        page.clear_notice();
        page.select(Some(Uuid::new_v4()));
        page.select(Some(session));
        assert!(
            rest_stands(&footer(&mut page, &mut book, &runs)),
            "a page change and another session keep the rest's Undo"
        );
        // The next act on the rest (its ruling) ends it.
        let rest = book
            .events()
            .iter()
            .find(|event| event.kind == Kind::LongRest)
            .expect("the rest")
            .id
            .clone();
        with_bare_plan(&runs, runs.revision(), None, |plan| {
            page.gv_plan_act(
                PlanAct::RestRuling(rest, false),
                &mut book,
                plan,
                None,
                &ctx,
            );
        });
        assert!(
            !rest_stands(&footer(&mut page, &mut book, &runs)),
            "the next act on the rest ends its add's Undo"
        );
    }

    /// A Timeline fight resumes by its run's ID, with no planned source: the row offers its
    /// paused run, and `Resume` asks for that run's file (not another run of the same fight).
    /// An ended or unreadable run, or the run already open, offers none. The plan's rows and acts.
    #[test]
    fn iter5_c_timeline_fight_resumes_by_run_id_without_a_planned_source() {
        use crate::encounter_run::{SavedRunInfo, Standing};
        use crate::sessions::page::gpui_facade::{PlanAct, PlanRow};
        let session = Uuid::new_v4();
        let run = Uuid::new_v4();
        let mut book = Book::default();
        book.add(Kind::Encounter, Some(session));
        book.events_mut()[0].title = "Bridge Ambush".into();
        book.events_mut()[0].result = "Round 2".into();
        book.events_mut()[0].run = Some(run);
        let saved = SavedRunInfo {
            id: Some(run),
            label: "Round 2".into(),
            unsent: vec!["Kestrel".into()],
            ..SavedRunInfo::fixture(
                "source-deleted/run.json",
                "Bridge Ambush",
                Standing::Unfinished,
            )
        };
        let mut other = saved.clone();
        other.id = Some(Uuid::new_v4());
        other.path = PathBuf::from("other-run.json");
        let mut page = Sessions {
            selected: Some(session),
            ..Default::default()
        };
        let mut runs = vec![other, saved.clone()];
        let ctx = crate::state_context::StateContext::new();
        let mut revisions = crate::design::memo::Revised::new(());
        let resume = |page: &mut Sessions,
                      book: &mut Book,
                      runs: &[SavedRunInfo],
                      open: Option<Uuid>,
                      revision| {
            with_bare_plan(runs, revision, open, |plan| {
                page.gv_plan(book, plan, None)
                    .rows
                    .into_iter()
                    .find_map(|row| match row {
                        PlanRow::Event(event) if event.label == "Bridge Ambush" => event.saved,
                        _ => None,
                    })
                    .map(|saved| saved.path)
            })
        };
        let path = resume(&mut page, &mut book, &runs, None, revisions.revision())
            .expect("the row offers its paused run");
        assert_eq!(path, saved.path, "the run by its ID, not the other run");
        with_bare_plan(&runs, revisions.revision(), None, |plan| {
            page.gv_plan_act(PlanAct::Resume(path), &mut book, plan, None, &ctx);
        });
        assert_eq!(page.wants_saved_run.as_ref(), Some(&saved.path));
        runs[1].standing = Standing::Ended;
        revisions.revise(|_| crate::design::memo::Changed::Yes);
        let revision = revisions.revision();
        assert_eq!(
            resume(&mut page, &mut book, &runs, None, revision),
            None,
            "an ended run"
        );
        runs[1].standing = Standing::Unfinished;
        revisions.revise(|_| crate::design::memo::Changed::Yes);
        let revision = revisions.revision();
        assert_eq!(
            resume(&mut page, &mut book, &runs, Some(run), revision),
            None,
            "the open run is not resumed"
        );

        // One recipe for every kind's row (audit: plan event rows showed different fields per
        // kind): the day first (a Day row's name says it), then the event's own facts, then its
        // state. A Day, a Travel with a length and a place, a long rest, and an event with a
        // result, after the paused fight.
        let day = book.add(Kind::Day, Some(session));
        let travel = book.add(Kind::Travel, Some(session));
        let rest = book.add_long_rest(session);
        let fell = book.add(Kind::Event, Some(session));
        for (id, duration, place, result) in [
            (&travel, "2 days", "Old road", ""),
            (&fell, "", "", "The bridge fell"),
        ] {
            let event = book.event_mut(id).unwrap();
            event.duration = duration.into();
            event.place = place.into();
            event.result = result.into();
        }
        let rows: Vec<(String, String, String)> =
            with_bare_plan(&runs, revisions.revision(), None, |plan| {
                page.gv_plan(&mut book, plan, None)
                    .rows
                    .into_iter()
                    .filter_map(|row| match row {
                        PlanRow::Event(event) => Some((event.id, event.facts, event.summary)),
                        _ => None,
                    })
                    .collect()
            });
        let row = |id: &str| {
            rows.iter()
                .find(|(row, ..)| row == id)
                .map(|(_, facts, summary)| (facts.as_str(), summary.as_str()))
                .unwrap()
        };
        assert_eq!(row(&day), ("", ""), "a Day row's name is its day");
        assert_eq!(row(&travel), ("Day 1 · 2 days · Old road", ""));
        // The journey moved the clock two days on.
        assert_eq!(row(&rest), ("Day 3", ""), "its ruling follows as a status");
        assert_eq!(row(&fell), ("Day 3", "The bridge fell"));
        let fight = &book.events()[0].id;
        assert!(
            !row(fight).1.is_empty() && !row(fight).0.contains(row(fight).1),
            "a fight's state follows its facts: {rows:?}"
        );

        // Issue #1041, at scale, through the displayed plan: 200 planned fights not yet played,
        // half with a paused run their save names and half with a paused run of a save that
        // names none, and 200 played fights whose runs ended. The rows look each run up: a
        // rebuild walks each run row at most once, and each fight row shows its own run.
        let dir = tempfile::tempdir().unwrap();
        let links: String = (0..200).map(|n| format!("- [[Fight {n}]]\n")).collect();
        let note = plan_note(
            dir.path(),
            1,
            "One",
            "2026-11-01",
            &format!("## Plan for tonight\n\n{links}"),
        );
        let mut fights: Vec<PlanFight> = (0..200)
            .map(|n| PlanFight {
                id: Uuid::new_v4(),
                ..planned_fight(&format!("Fight {n}"), &format!("Encounters/Fight {n}.md"))
            })
            .collect();
        let mut played = Book::default();
        let mut listed = Vec::new();
        for (n, fight) in fights.iter().enumerate() {
            listed.push(SavedRunInfo {
                path: PathBuf::from(format!("run-{n}.json")),
                id: Some(Uuid::new_v4()),
                source: n.is_multiple_of(2).then_some(fight.id),
                encounter: fight.name.clone(),
                ..saved.clone()
            });
            let ended = Uuid::new_v4();
            listed.push(SavedRunInfo {
                path: PathBuf::from(format!("ended-{n}.json")),
                id: Some(ended),
                source: Some(Uuid::new_v4()),
                encounter: format!("Played {n}"),
                standing: Standing::Ended,
                ..saved.clone()
            });
            played.add(Kind::Encounter, Some(note.id));
            let event = played.events_mut().last_mut().unwrap();
            event.title = format!("Played {n}");
            event.run = Some(ended);
        }
        // The fights' runs as `Encounters::plan_fights` resolves them, once for the change.
        let listed = crate::saved_runs::SavedRuns::new(listed);
        let now = crate::saved_runs::RunsNow::new(None, &listed);
        for fight in &mut fights {
            fight.saved = now.unfinished_of(fight.id).cloned();
        }
        crate::encounters::resolve_unsourced(&mut fights, &now);
        let still = revisions.revision();
        let plan = Plan {
            targets: targets(&fights, &[]),
            fights: &fights,
            fight_of_run: &crate::encounters::fight_of_run(&fights),
            saved_runs: &listed,
            ..Plan::empty(still)
        };
        let mut page = Sessions {
            selected: Some(note.id),
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            folder: Some(dir.path().to_owned()),
            draft: Some(Draft::open(&note.path, note.id).unwrap()),
            ..Sessions::default()
        };
        let before = crate::saved_runs::rows_walked();
        let rows = page.gv_plan(&mut played, &plan, None).rows;
        let walked = crate::saved_runs::rows_walked() - before;
        let shown: Vec<_> = rows
            .iter()
            .filter_map(|row| match row {
                PlanRow::Fight(row) => Some(row),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), 200, "each planned fight is a row");
        for row in shown {
            let saved = row
                .saved
                .as_ref()
                .expect("each fight row shows its paused run");
            let n: usize = row.name["Fight ".len()..].parse().unwrap();
            if n.is_multiple_of(2) {
                assert_eq!(
                    saved.source,
                    Some(row.id),
                    "{}: the run its save names",
                    row.name
                );
            } else {
                assert_eq!(
                    (saved.source, saved.encounter.as_str()),
                    (None, row.name.as_str()),
                    "{}: the run saved under its name",
                    row.name
                );
            }
        }
        assert!(
            walked <= listed.len(),
            "a rebuild of the plan walks each run row at most once: {walked} for {} rows",
            listed.len()
        );
    }

    /// `Add rewards` and its Undo are note acts: an edit on disk a moment before stays, each add
    /// writes its block under `Loot and rewards` and asks the note to show it, and the footer's
    /// Undo of A takes back A's block alone while B's stays.
    #[test]
    fn rewards_are_a_note_act_with_their_own_undo() {
        // The run writer is the app's (`src/encounter_run.rs`), reached here through Encounters.
        use splat_encounters_ui::encounter_run::{Participant, write_ended_run_with};
        let root = tempfile::tempdir().unwrap();
        let (sessions, runs) = (root.path().join("Sessions"), root.path().join("Runs"));
        fs::create_dir_all(&sessions).unwrap();
        let campaign = Uuid::new_v4();
        let creature = |name: &str, cr: &str| {
            let fields = format!(
                "splat_id: {}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{type: beast, cr_text: \"{cr}\"}}\nsplat_stats:\n  max_hp: {{value: 11}}\n  armor_class: {{value: 13}}\n",
                Uuid::new_v4()
            );
            let text =
                splat::content::formats::fixture("Fixture.md", &fields, "\n## Actions\nBite.\n");
            splat::content::Entry::parse("creature.md", &text.unwrap()).unwrap()
        };
        let joined = |key: &str, entry| {
            Participant::new(
                key.into(),
                "enemies".into(),
                entry,
                &serde_yaml_ng::Mapping::new(),
                true,
            )
            .unwrap()
        };
        // Each fight ends with its first creature at 0 HP, as the run file holds it.
        let ended = |name: &str, details: &str, participants| {
            let fact =
                write_ended_run_with(campaign, &runs, name, None, "Won", participants, details)
                    .unwrap();
            let path = crate::encounter_run::find_run(&runs, campaign, fact.id).unwrap();
            let mut saved: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            saved["state"]["participants"][0]["hp"] = 0.into();
            fs::write(&path, saved.to_string()).unwrap();
            fact
        };
        let bridge = ended(
            "Bridge",
            "# Bridge\n\n## Loot\n\n- 30 gp\n",
            vec![
                joined("wolf", creature("Wolf", "1 (XP 200; PB +2)")),
                joined("wolf2", creature("Wolf", "1 (XP 200; PB +2)")),
            ],
        );
        let shrine = ended(
            "Shrine",
            "# Shrine",
            vec![joined("varra", creature("Captain Varra", ""))],
        );
        let note = plan_note(
            &sessions,
            2,
            "The Crossing",
            "2026-11-01",
            "## What happened\n\n## Loot and rewards\n\n## Open threads\n\n",
        );
        let mut book = Book::default();
        book.open(Some(&sessions));
        book.record_run(&bridge, Some(note.id), false);
        book.record_run(&shrine, Some(note.id), false);
        let id = |name: &str| {
            book.events()
                .iter()
                .find(|event| event.title == name)
                .unwrap()
                .id
                .clone()
        };
        let (a, b) = (id("Bridge"), id("Shrine"));
        let read = || fs::read_to_string(&note.path).unwrap();
        let mut page = Sessions {
            selected: Some(note.id),
            notes: crate::design::memo::Revised::new(vec![note.clone()]),
            folder: Some(sessions.clone()),
            draft: Some(Draft::open(&note.path, note.id).unwrap()),
            campaign: Some(crate::persistence::Campaign::local(
                campaign,
                "Marches",
                root.path(),
            )),
            ..Sessions::default()
        };
        let still = crate::design::memo::Revised::new(()).revision();
        let plan = Plan {
            run_directory: Some(runs.clone()),
            ..Plan::empty(still)
        };
        let block_a = format!(
            "- [[Timeline#^{a}|Bridge]]\n  - XP 200 for 1 at 0 HP · 1 still stood (XP 200)\n  - 30 gp\n"
        );
        let block_b = format!(
            "- [[Timeline#^{b}|Shrine]]\n  - XP 0. XP not known for Captain Varra: enter an award here.\n"
        );
        let before_probe = read();
        let original = before_probe.trim_end_matches('\n').replace('\n', "\r\n");

        // Rewards for A and B, then Undo in either order: the whole file is back, byte for
        // byte, with the heading there, added, or right before the next heading, and on `\r\n`.
        // An Add whose write failed and whose retry wrote it has an Undo that works too.
        let add_rewards = |page: &mut Sessions, book: &mut Book, event: &str, run| {
            page.do_rewards_act((RewardsAct::Add(event.to_owned(), run), None), book, &plan);
        };
        let press_of = |page: &mut Sessions, book: &mut Book, fight: &str| {
            page.gv_plan_footer(&PaneFrame::new(), book, &plan, None)
                .iter()
                .find(|line| line.words.contains(&format!("Rewards for “{fight}”")))
                .and_then(crate::design::outcome::plain::PlainLine::press_undo)
        };
        // A Run press is a press on one saved fight in one session, even if the
        // editor moves to another note before it arrives.
        let other = plan_note(&sessions, 3, "Market", "2026-11-02", "Next week.\n");
        page.refresh();
        let show = |page: &mut Sessions, book: &mut Book| {
            let Some(RewardRow::Ready(row, _)) = page.gv_run_rewards(book, bridge.id).unwrap()
            else {
                panic!("expected rewards for the bridge")
            };
            row
        };
        let path = crate::encounter_run::find_run(&runs, campaign, bridge.id).unwrap();
        let expected = splat_session_records::rewards::rewards(&path, campaign, bridge.id).unwrap();
        let press = |page: &mut Sessions, book: &mut Book, shown: &RunRewards| {
            page.gv_press_run_rewards(shown, book, Some(&runs), Some(&expected));
        };
        let add = show(&mut page, &mut book);
        assert_eq!(add.status, RewardStatus::Available);
        press(&mut page, &mut book, &add);
        let saved = read();
        assert!(
            page.caret_to_show.is_none(),
            "a Run press leaves the editor alone"
        );
        assert!(saved.contains(&block_a));
        let undo = show(&mut page, &mut book);
        assert!(undo.can_undo());
        page.select(Some(other.id));
        let next = fs::read_to_string(&other.path).unwrap();
        page.gv_last_time(&book, &plan);
        assert!(page.gv_previous_body().unwrap().1.contains(&block_a));
        page.gv_note_set("A question for the mayor.");
        let original_draft = page.draft.as_ref().unwrap().revision();
        assert_eq!(show(&mut page, &mut book).status, RewardStatus::InNotes);
        press(&mut page, &mut book, &add);
        assert_eq!(read(), saved, "two presses cannot duplicate a reward");
        let moved = sessions.join("Bridge renamed.md");
        fs::rename(&note.path, &moved).unwrap();
        press(&mut page, &mut book, &undo);
        assert_eq!(fs::read_to_string(&moved).unwrap(), before_probe);
        assert_eq!(
            show(&mut page, &mut book).status,
            RewardStatus::Available,
            "Undo follows a move before the next scan"
        );
        fs::rename(&moved, &note.path).unwrap();
        page.refresh();
        assert_eq!(read(), before_probe, "restore the first file exactly");
        page.gv_last_time(&book, &plan);
        assert!(!page.gv_previous_body().unwrap().1.contains(&block_a));
        assert_eq!(show(&mut page, &mut book).status, RewardStatus::Available);
        press(&mut page, &mut book, &add);
        assert_eq!(read(), saved);
        press(&mut page, &mut book, &undo);
        assert_eq!(read(), saved, "an old press cannot undo a later addition");
        assert_eq!(page.selected, Some(other.id));
        let active = page.draft.as_ref().unwrap();
        assert_eq!(active.revision(), original_draft);
        assert!(active.unsaved() && active.body.contains("A question for the mayor."));
        assert_eq!(fs::read_to_string(&other.path).unwrap(), next);
        page.select(Some(note.id));
        assert!(
            fs::read_to_string(&other.path)
                .unwrap()
                .contains("A question for the mayor.")
        );
        let take_back = press_of(&mut page, &mut book, "Bridge").unwrap();
        page.gv_plan_press(take_back, &mut book, &plan);
        assert_eq!(read(), before_probe, "the plan shares Run’s Undo");

        let copied = sessions.join("sync copy.md");
        fs::copy(&note.path, &copied).unwrap();
        press(&mut page, &mut book, &add);
        assert_eq!(read(), before_probe);
        assert!(page.gv_run_rewards(&mut book, bridge.id).is_err());
        fs::remove_file(copied).unwrap();
        page.refresh();
        let duplicate = runs.join("second.json");
        fs::copy(&path, &duplicate).unwrap();
        press(&mut page, &mut book, &add);
        assert_eq!(read(), before_probe);
        assert!(show(&mut page, &mut book).notice.is_some());
        fs::rename(&duplicate, runs.join("second.old")).unwrap();
        fs::rename(&path, &duplicate).unwrap();
        let changed = splat_session_records::rewards::Rewards::default();
        page.gv_press_run_rewards(&add, &mut book, Some(&runs), Some(&changed));
        assert_eq!(read(), before_probe, "never record stale treasure");
        fs::rename(&duplicate, &path).unwrap();
        book.edit_event(&a, |event| {
            event.move_run_to(other.id);
        });
        press(&mut page, &mut book, &add);
        assert_eq!(read(), before_probe);
        assert_eq!(show(&mut page, &mut book).session, other.label());
        book.edit_event(&a, |event| {
            event.move_run_to(note.id);
        });
        book.save();
        // An unrelated local edit can keep an old owner visible after a sync.
        let mut outside = Book::default();
        outside.open(Some(&sessions));
        assert!(book.edit_event(&b, |event| event.title = "Waiting edit".into()));
        assert!(outside.edit_event(&a, |event| {
            event.move_run_to(other.id);
        }));
        outside.save();
        press(&mut page, &mut book, &add);
        assert_eq!(read(), before_probe, "do not trust a stale Timeline owner");
        assert!(book.unsaved() && book.events().iter().any(|e| e.title == "Waiting edit"));
        assert!(show(&mut page, &mut book).notice.is_some());
        outside.edit_event(&a, |event| {
            event.move_run_to(note.id);
        });
        outside.save();
        book = outside;

        book.edit_event(&a, |event| {
            event.record_play(Some(other.id), 9);
        });
        book.save();
        let Some(RewardRow::Choose(choices)) = page.gv_run_rewards(&mut book, bridge.id).unwrap()
        else {
            panic!("choose between both sessions")
        };
        assert_eq!(choices.len(), 2);
        page.gv_choose_reward_session(bridge.id, other.id);
        let chosen = show(&mut page, &mut book);
        let other_before = fs::read_to_string(&other.path).unwrap();
        press(&mut page, &mut book, &chosen);
        assert_eq!(read(), before_probe);
        assert!(fs::read_to_string(&other.path).unwrap().contains(&block_a));
        page.rewards.destination = None;
        page.rewards.choices = None;
        let existing = show(&mut page, &mut book);
        assert_eq!(existing.status, RewardStatus::InNotes);
        assert_eq!(existing.session, other.label());
        page.select(Some(other.id));
        let take_back = press_of(&mut page, &mut book, "Bridge").unwrap();
        page.gv_plan_press(take_back, &mut book, &plan);
        assert_eq!(fs::read_to_string(&other.path).unwrap(), other_before);
        page.select(Some(note.id));
        book.edit_event(&a, |event| {
            event.move_run_to(note.id);
        });
        book.save();

        // A repaired note may be in the list before its editor opens.
        page.draft = None;
        press(&mut page, &mut book, &add);
        assert_eq!(read(), saved);
        let repaired = show(&mut page, &mut book);
        press(&mut page, &mut book, &repaired);
        assert_eq!(read(), before_probe);
        page.select(Some(note.id));

        let compact = before_probe.replace(
            "## Loot and rewards\n\n## Open threads",
            "## Loot and rewards\n## Open threads",
        );
        assert_ne!(compact, before_probe);
        let no_heading = before_probe.replace("## Loot and rewards\n", "");
        fs::write(&note.path, &before_probe).unwrap();
        page.draft = Some(Draft::open(&note.path, note.id).unwrap());
        page.rewards = Rewards::default();
        add_rewards(&mut page, &mut book, &a, bridge.id);
        let after_a = read();
        let draft = page.draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str("Reed."));
        draft.edited();
        draft.body.undo().unwrap();
        draft.edited();
        assert_eq!(read(), after_a);
        assert_eq!(draft.text(), after_a);
        add_rewards(&mut page, &mut book, &b, shrine.id);
        let undo = press_of(&mut page, &mut book, "Bridge").unwrap();
        page.gv_plan_press(undo, &mut book, &plan);
        let now = read();
        assert!(now.contains(&block_b));
        assert!(
            !now.contains(&block_a),
            "every save since A was a rewards write"
        );
        let mut discrepancies = Vec::new();
        for (label, start, reverse, fail_add) in [
            ("existing heading", &before_probe, false, false),
            ("added heading", &no_heading, false, false),
            ("adjacent headings", &compact, false, false),
            ("CRLF, A then B", &original, false, false),
            ("CRLF, B then A", &original, true, false),
            ("failed Add, successful retry", &before_probe, false, true),
        ] {
            fs::write(&note.path, start).unwrap();
            page.draft = Some(Draft::open(&note.path, note.id).unwrap());
            page.rewards = Rewards::default();
            if fail_add {
                page.draft.as_mut().unwrap().failing_write = Some(28);
            }
            add_rewards(&mut page, &mut book, &a, bridge.id);
            if fail_add {
                let waiting = show(&mut page, &mut book);
                assert_eq!(waiting.status, RewardStatus::InDraft);
                assert!(waiting.can_undo());
                let draft = page.draft.as_mut().unwrap();
                assert!(draft.unsaved());
                draft.failing_write = None;
                draft.save();
                assert!(!draft.unsaved());
                let retried = show(&mut page, &mut book);
                assert_eq!(retried.status, RewardStatus::InNotes);
                assert!(retried.can_undo());
                assert!(
                    retried.notice.is_none(),
                    "a successful save ends the warning"
                );
                assert!(
                    !page
                        .gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None)
                        .iter()
                        .any(|line| line.words.contains(NOT_SAVED))
                );
            } else {
                add_rewards(&mut page, &mut book, &b, shrine.id);
            }
            assert!(read().contains(&block_a));
            let order = match (fail_add, reverse) {
                (true, _) => vec!["Bridge"],
                (false, true) => vec!["Shrine", "Bridge"],
                (false, false) => vec!["Bridge", "Shrine"],
            };
            for fight in order {
                page.save_pending();
                let press = press_of(&mut page, &mut book, fight).unwrap();
                page.gv_plan_press(press, &mut book, &plan);
            }
            if &read() != start {
                discrepancies.push((label, read()));
            }
        }
        assert!(
            discrepancies.is_empty(),
            "rewards Undo failed the exact byte round trip: {discrepancies:?}"
        );
        // An event-link update is a recorded act, and it ends the rewards record: A's Undo then
        // refuses with no byte changed, says why once, and is offered no more.
        let link_before = before_probe.replace(
            "## What happened",
            &format!("Following [[Timeline#^{b}|Slate ridge]].\n\n## What happened"),
        );
        fs::write(&note.path, &link_before).unwrap();
        add_rewards(&mut page, &mut book, &a, bridge.id);
        let draft = page.draft.as_ref().unwrap().clone();
        let linked = draft.body.as_str().replace("Slate ridge", "Drift ridge");
        page.update_event_link_notes(vec![(draft, linked)], "Drift ridge".into(), &book);
        assert!(
            page.link_update()
                .and_then(kept::LinkUpdate::writes)
                .is_some()
        );
        let updated = read();
        assert!(updated.contains("Drift ridge") && updated.contains(&block_a));
        let undo = press_of(&mut page, &mut book, "Bridge").unwrap();
        page.gv_plan_press(undo, &mut book, &plan);
        assert_eq!(read(), updated, "a refused Undo changes no byte");
        let footer = page.gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None);
        let refused =
            "Rewards for “Bridge” not taken back. The note changed after they were added.";
        assert!(
            footer.iter().any(|line| line.words.contains(refused)),
            "a refused Undo says why: {:?}",
            footer.iter().map(|line| &line.words).collect::<Vec<_>>()
        );
        assert!(
            press_of(&mut page, &mut book, "Bridge").is_none(),
            "a refused Undo is offered no more"
        );
        // A blank line typed and saved between the blocks ends both Undos.
        fs::write(&note.path, &before_probe).unwrap();
        add_rewards(&mut page, &mut book, &a, bridge.id);
        add_rewards(&mut page, &mut book, &b, shrine.id);
        let both = read();
        assert!(both.contains(&format!("{block_a}{block_b}")));
        let spaced = both.replace(&block_b, &format!("\n{block_b}"));
        let draft = page.draft.as_mut().unwrap();
        let words = draft
            .body
            .as_str()
            .replace(&block_b, &format!("\n{block_b}"));
        draft.body.own_words(words, None);
        draft.edited();
        page.save_pending();
        assert_eq!(read(), spaced);
        for fight in ["Bridge", "Shrine"] {
            let press = press_of(&mut page, &mut book, fight).unwrap();
            page.gv_plan_press(press, &mut book, &plan);
            assert_eq!(read(), spaced, "the saved blank line ends both Undos");
            assert!(press_of(&mut page, &mut book, fight).is_none());
        }
        page.rewards = Rewards::default();
        let mut failures = Vec::new();
        // Each case: the file before the act, an act (two for `typed`), then a change or none,
        // then Undo. Only an unbroken rewards record lets Undo change a byte.
        for (external_change, followed, typed) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (false, false, true),
        ] {
            fs::write(&note.path, if followed { &before_probe } else { &original }).unwrap();
            add_rewards(&mut page, &mut book, &a, bridge.id);
            if typed {
                add_rewards(&mut page, &mut book, &b, shrine.id);
            }
            let footer = page.gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None);
            let undo_of = |words: &str| {
                footer
                    .iter()
                    .find(|line| line.words.contains(words))
                    .and_then(crate::design::outcome::plain::PlainLine::press_undo)
                    .unwrap()
            };
            let undo = undo_of("Rewards for “Bridge”");
            let undo_b = typed.then(|| undo_of("Rewards for “Shrine”"));
            let expected = if typed {
                // A letter the DM types, saved: the file changed by another writer since both
                // acts, so both Undos refuse and no byte changes.
                let draft = page.draft.as_mut().unwrap();
                draft.body.own(|body| body.push_str("Q"));
                draft.edited();
                draft.save();
                read()
            } else if external_change {
                let synced = if followed {
                    read().replace(
                        "## What happened",
                        "The gate stayed shut.\n\n## What happened",
                    )
                } else {
                    read().replace('\n', "\r\n")
                };
                fs::write(&note.path, &synced).unwrap();
                if followed {
                    page.draft.as_mut().unwrap().follow_disk();
                }
                synced
            } else {
                original.clone()
            };
            page.gv_plan_press(undo, &mut book, &plan);
            if let Some(undo_b) = undo_b {
                page.gv_plan_press(undo_b, &mut book, &plan);
                let footer = page.gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None);
                assert!(
                    footer
                        .iter()
                        .any(|line| line.words.contains(REWARDS_UNDO_ENDED)),
                    "a refused Undo says why: {:?}",
                    footer.iter().map(|line| &line.words).collect::<Vec<_>>()
                );
            }
            if read() != expected {
                failures.push((external_change, followed, typed));
            }
            if typed {
                // Back to the file before the acts, for the steps below.
                fs::write(&note.path, &before_probe).unwrap();
                page.draft.as_mut().unwrap().follow_disk();
                page.rewards.done.clear();
            }
        }
        assert!(
            failures.is_empty(),
            "Undo changed the wrong bytes (external change = {failures:?})"
        );
        fs::write(&note.path, before_probe).unwrap();
        // An edit on disk a moment before is in the words that the act changes.
        let outside = read().replace("## What happened\n", "## What happened\n\nThe ford held.\n");
        fs::write(&note.path, &outside).unwrap();
        add_rewards(&mut page, &mut book, &a, bridge.id);
        let with_a = outside.replace(
            "## Loot and rewards\n\n",
            &format!("## Loot and rewards\n\n{block_a}\n"),
        );
        assert_eq!(read(), with_a);
        let shown = page.gv_take_caret_to_show(&crate::sessions::NoteView::Page);
        let body = page
            .gv_note_words(&crate::sessions::NoteView::Page)
            .unwrap_or_default();
        assert!(
            shown.is_some_and(|at| body[..at].ends_with("30 gp")),
            "the note beside the plan is asked to show the block's last line: {shown:?}"
        );
        // B: another fight's rewards. A's Undo stays. B's jump waits for the editor. The act's
        // write has its own Undo, so the note's typing history ends there. Two own writes that
        // leave the same words give the history real steps first.
        {
            let draft = page.draft.as_mut().unwrap();
            let words = draft.body.as_str().to_owned();
            draft.body.own(|body| body.push_str("Typed."));
            draft.body.own(|body| {
                let _ = body.replace(words);
            });
            assert_eq!(
                draft.body.steps(),
                (2, 0),
                "the history has steps before the act"
            );
        }
        add_rewards(&mut page, &mut book, &b, shrine.id);
        assert_eq!(
            page.draft.as_ref().map(|draft| draft.body.steps()),
            Some((0, 0)),
            "the rewards write ends the note's typing history"
        );
        let with_both = with_a.replace(&block_a, &format!("{block_a}{block_b}"));
        assert_eq!(read(), with_both);
        let lines = page.gv_plan_footer(&PaneFrame::new(), &mut book, &plan, None);
        let undo_of = |words: &str| {
            lines
                .iter()
                .find(|line| line.words.contains(words))
                .and_then(crate::design::outcome::plain::PlainLine::press_undo)
                .unwrap_or_else(|| panic!("no Undo for {words:?}"))
        };
        let undo_a = undo_of("Rewards for “Bridge”");
        assert!(
            lines
                .iter()
                .any(|line| line.words.contains("Rewards for “Shrine”")
                    && line.press_undo().is_some()),
            "B's result keeps its Undo"
        );
        // Undo of A takes back A's block alone; B's stays.
        page.gv_plan_press(undo_a, &mut book, &plan);
        assert_eq!(read(), with_both.replace(&block_a, ""));
        // A later write of the note (here A's Undo) ends B's waiting jump: its place is gone.
        assert_eq!(
            page.gv_take_caret_to_show(&crate::sessions::NoteView::Page),
            None,
            "a later write of the note ends the jump"
        );
        // An explicit request for the keyboard (Ctrl+J, Write) owns the caret: it ends a jump.
        // Neither request changes the note. The request itself ends the jump.
        let revision = page.draft.as_ref().map(Draft::revision);
        page.focus_notes = Some(super::super::NoteLine::Play);
        let _ = page.gv_take_focus();
        assert_eq!(page.draft.as_ref().map(Draft::revision), revision);
        add_rewards(&mut page, &mut book, &a, bridge.id);
        let revision = page.draft.as_ref().map(Draft::revision);
        page.focus_notes = Some(super::super::NoteLine::Play);
        let _ = page.gv_take_focus();
        assert_eq!(
            page.draft.as_ref().map(Draft::revision),
            revision,
            "the second request changed no words"
        );
        assert_eq!(
            page.gv_take_caret_to_show(&crate::sessions::NoteView::Page),
            None,
            "the DM's request for the keyboard ends the jump"
        );
        // The jump is the page's note editor's: the Notes panel never takes it, and the panel
        // coming back, the DM opening the notes, or a source toggle each end it.
        let pending = |page: &mut Sessions| {
            page.caret_to_show = page
                .draft
                .as_ref()
                .and_then(|draft| draft.body.place_now(10..10))
                .map(|place| (note.id, place));
        };
        pending(&mut page);
        assert_eq!(
            page.gv_take_caret_to_show(&crate::sessions::NoteView::Panel),
            None,
            "the panel never takes it"
        );
        assert!(
            page.gv_take_caret_to_show(&crate::sessions::NoteView::Page)
                .is_some(),
            "the page's editor does"
        );
        for (end, why) in [
            (
                Sessions::notes_come_back as fn(&mut Sessions),
                "the Notes panel coming back",
            ),
            (
                |page: &mut Sessions| page.toggle_notes(false),
                "opening the Notes panel",
            ),
            (Sessions::gv_cancel_note_jump, "the source toggle"),
        ] {
            pending(&mut page);
            end(&mut page);
            assert_eq!(
                page.gv_take_caret_to_show(&crate::sessions::NoteView::Page),
                None,
                "{why} ends the jump"
            );
        }
    }

    /// #979: the Add menus' names are made once for each read of the fights (the plan view's
    /// data), and a search reads only the names its words can be in, at 1,000 and at the design
    /// size of 10,000 fights and groups: the same names are tested at both sizes, a quiet frame
    /// and the same words again test none, and the menu lists what holding the words lists.
    #[test]
    fn add_menus_read_only_the_names_their_words_can_be_in() {
        use splat_content::matching::NAMES_TESTED;
        let tested = || NAMES_TESTED.replace(0);
        let words = [
            "Bridge", "Ambush", "Mill", "Pond", "Wolves", "the", "Ash", "Road",
        ];
        let mut reads = Vec::new();
        for count in [1_000, 10_000] {
            let mut fights: Vec<PlanFight> = (0..count)
                .map(|at| {
                    let name = format!("{} {} {at}", words[at % 8], words[(at / 8) % 8]);
                    PlanFight {
                        id: Uuid::new_v4(),
                        ..planned_fight(&name, &format!("{name}.md"))
                    }
                })
                .collect();
            fights.extend((0..3).map(|at| PlanFight {
                id: Uuid::new_v4(),
                ..planned_fight(&format!("Saltrunner Raid {at}"), "")
            }));
            // A name a link reads as a heading of another fight's (`Bridge #2` → `Bridge`), and a
            // sync copy that keeps its fight's id under a new name.
            let copied = Uuid::new_v4();
            fights.extend([
                PlanFight {
                    id: Uuid::new_v4(),
                    ..planned_fight("Bridge", "Encounters/Bridge.md")
                },
                PlanFight {
                    id: Uuid::new_v4(),
                    ..planned_fight("Bridge #2", "Encounters/Bridge #2.md")
                },
                PlanFight {
                    id: copied,
                    ..planned_fight("Wolf Den", "Encounters/Wolf Den.md")
                },
                PlanFight {
                    id: copied,
                    ..planned_fight("Wolf Den Copy", "Encounters/Wolf Den Copy.md")
                },
            ]);
            let group = |name: String| {
                let group = crate::encounter_run::RunGroup::empty(
                    Uuid::new_v4(),
                    format!("{name}.md"),
                    name,
                );
                std::sync::Arc::new(crate::encounter_run::RunGroup {
                    side: "enemies".into(),
                    ..group
                })
            };
            let mut groups: Vec<_> = (0..count / 10)
                .map(|at| group(format!("{} Pack {at}", words[at % 8])))
                .collect();
            groups.push(group("Saltrunner Crew".into()));
            // A group that shares a fight's name: a pick of either is refused.
            groups.push(group("Bridge Bridge 0".into()));
            let read = crate::design::memo::Revised::new(()).revision();
            let plan = Plan {
                targets: targets(&fights, &groups),
                fights: &fights,
                groups: &groups,
                ..Plan::empty(read)
            };
            // Issue #1152: as many Timeline events, all of another session, and three of the
            // plan's own: the plan reads its session's events from the book's index by session.
            let mut book = Book::default();
            let other = Some(Uuid::new_v4());
            book.events_mut().extend((0..count).map(|at| {
                crate::timeline::Event::new(format!("t-{at}"), crate::timeline::Kind::Event, other)
            }));
            book.events_mut().extend((0..3).map(|at| {
                crate::timeline::Event::new(format!("own-{at}"), crate::timeline::Kind::Event, None)
            }));
            book.touch();
            let mut page = Sessions::default();
            tested();
            let view = page.gv_plan(&mut book, &plan, None);
            assert_eq!(
                tested(),
                fights.len() + groups.len(),
                "the names are read once, with the plan view's data"
            );
            let walked = splat_session_records::walks::rows_walked();
            let again = page.gv_plan(&mut book, &plan, None);
            assert_eq!(tested(), 0, "a quiet frame reads no name");
            assert_eq!(
                splat_session_records::walks::rows_walked() - walked,
                3,
                "a quiet frame walks the session's own three events, not the timeline's {count}"
            );
            // Review of PR 1184: a move of one of the plan's events, then its title typed in the
            // plan. The plan edits through the book's one edit path, which ends the move's Undo.
            book.place_with_undo("own-2", &crate::timeline::Place::Start)
                .expect("a move");
            assert_eq!(book.placed_shown().count(), 1, "the move has its Undo");
            assert!(book.replace_text(
                &book.of_event("own-2"),
                crate::timeline::EventText::Title,
                "",
                "Moved here.",
            ));
            assert_eq!(
                book.placed_shown().count(),
                0,
                "a title typed in the plan ends the move's Undo"
            );
            assert_eq!(view.menus.revision(), again.menus.revision());
            let mut asked = Vec::new();
            for (group, search) in [
                (false, ""),
                (false, "saltrun"),
                (false, "  Raid 2 "),
                (false, "unner r"),
                (true, "saltrunner"),
                (true, "zzz"),
            ] {
                let choices = view.menus.choices(group);
                let found = choices.find(&search.trim().to_lowercase(), &[]);
                let read = tested();
                let listed: Vec<String> = choices
                    .rows(&found, 0..found.len())
                    .into_iter()
                    .map(|row| row.words)
                    .collect();
                let query = search.trim().to_lowercase();
                let all = choices.find("", &[]);
                let every: Vec<String> = choices
                    .rows(&all, 0..all.len())
                    .into_iter()
                    .map(|row| row.words)
                    .filter(|name| name.to_lowercase().contains(&query))
                    .collect();
                tested();
                assert_eq!(listed, every, "{search:?}: the names that hold the words");
                assert!(
                    choices.len() > FIGHT_SEARCH_FROM,
                    "a long list has a search"
                );
                if !search.is_empty() {
                    assert!(
                        read <= 3,
                        "{search:?}: names its words are not in cost nothing ({read} at {count})"
                    );
                }
                asked.push((read, listed.len().min(3)));
            }
            reads.push(asked);
            // A pick is of a file: its link is written only when the plan's own reader and match
            // read it as that file, and anything else is refused with its reason.
            let file_of = |name: &str| {
                let fight = fights.iter().find(|fight| fight.name == name).unwrap();
                AddFile {
                    id: fight.id,
                    path: fight.path.as_str().into(),
                }
            };
            assert_eq!(
                plan.targets.run_fight(None, "Bridge #2"),
                fights.iter().position(|fight| fight.name == "Bridge #2"),
                "an unsourced run title is not a heading link"
            );
            let pick = |name: &str| plan_link_to(&plan, false, &file_of(name));
            assert_eq!(
                pick("Ambush Bridge 1"),
                Ok("[[Ambush Bridge 1|Ambush Bridge 1]]".to_owned())
            );
            assert_eq!(
                pick("Bridge"),
                Ok("[[Encounters/Bridge|Bridge]]".to_owned())
            );
            for (name, why) in [
                ("Bridge Bridge 0", "More than one fight or group is named"),
                ("Bridge #2", "would not lead to Encounters/Bridge #2.md"),
                (
                    "Wolf Den",
                    "Another file has the id of Encounters/Wolf Den.md",
                ),
                (
                    "Wolf Den Copy",
                    "Another file has the id of Encounters/Wolf Den Copy.md",
                ),
            ] {
                let picked = pick(name);
                assert!(
                    picked.as_ref().is_err_and(|words| words.contains(why)),
                    "{name}: refused, {why:?}: {picked:?}"
                );
            }
            let gone = AddFile {
                id: Uuid::new_v4(),
                path: "Encounters/Gone.md".into(),
            };
            assert!(
                plan_link_to(&plan, false, &gone)
                    .is_err_and(|why| why.contains("Encounters/Gone.md is no longer")),
                "a file that left the lists is refused"
            );
        }
        assert_eq!(reads[0], reads[1], "the same reads at 1,000 and at 10,000");
    }

    /// A plan with these saved runs and nothing else, all its revisions `revision`: the
    /// Session page's view of the rest of the app in a plan test.
    fn with_bare_plan<R>(
        saved_runs: &[crate::encounter_run::SavedRunInfo],
        revision: crate::design::memo::Revision,
        open_run: Option<Uuid>,
        act: impl FnOnce(&Plan<'_>) -> R,
    ) -> R {
        let saved_runs = &crate::saved_runs::SavedRuns::new(saved_runs.to_vec());
        let plan = Plan {
            saved_runs,
            open_run,
            open_state: "Round 2".into(),
            ..Plan::empty(revision)
        };
        act(&plan)
    }
}
