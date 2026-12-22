//! The rows of a session's plan, and the acts of the DM on them.
use super::plan::Target;
use super::{Plan, Sessions};
use crate::design::outcome::PaneFrame;
use crate::resolved::Resolved;
use crate::state_context::StateContext;
use crate::timeline::Book;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

pub use super::plan::{
    AddFile, AddNames, FightCell, FooterLine, FooterPress, PlayedFault, SceneInput, log_notice,
    log_room,
};

pub enum PlanRow {
    Event(EventRow),
    Fight(FightRow),
    Group(GroupRow),
    Scene(SceneRow),
    Many(ManyRow),
}

pub struct EventRow {
    pub kind: crate::timeline::Kind,
    pub id: String,
    pub icon: &'static str,
    pub label: String,
    pub facts: String,
    pub summary: String,
    pub warning: Option<String>,
    pub restores: Option<crate::design::Status<'static>>,
    pub open: bool,
    pub running: bool,
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    pub saved_fight: Option<String>,
    pub ended: Option<Uuid>,
    pub offer: Option<Box<super::RewardOffer>>,
    pub linked: bool,
    pub reference: Option<String>,
    pub rolls: bool,
    pub details: Option<EventDetails>,
}

pub struct EventDetails {
    pub title: String,
    pub place: String,
    pub fight: bool,
    pub running: bool,
    pub rest: Option<bool>,
    pub journey: bool,
}

pub struct TravelView {
    pub id: String,
    pub length: String,
    pub help: Option<String>,
    pub focus_length: bool,
    pub plan: super::plan::JourneyPlan,
}

pub struct FightRow {
    pub members: Vec<String>,
    pub position: usize,
    pub name: String,
    pub path: String,
    pub id: Uuid,
    pub roster: String,
    pub roster_with_party: Option<String>,
    pub difficulty: Vec<(String, bool)>,
    pub running: bool,
    pub saved: Option<crate::encounter_run::SavedRunInfo>,
    pub open: bool,
    pub day: Option<String>,
}

pub struct GroupRow {
    pub id: Uuid,
    pub join_blocked: Option<&'static str>,
    pub members: Option<Vec<String>>,
    pub position: usize,
    pub name: String,
    pub path: String,
    pub summary: String,
    pub edit_word: &'static str,
    pub joins_fight: bool,
    pub warnings: Vec<String>,
    pub problems: Vec<String>,
    pub refused: Option<String>,
}

impl GroupRow {
    pub fn second(&self) -> String {
        format!("Group · {}", self.summary)
    }
}

pub struct SceneRow {
    pub name: String,
    pub nested: usize,
    pub task: crate::sessions::TaskLine,
    pub slot: (usize, usize),
    pub line: usize,
    pub done: bool,
    pub words: String,
    pub detail: Option<String>,
    pub not_found: bool,
    pub fights: Vec<String>,
    pub logs: Vec<String>,
}

impl FightRow {
    pub fn second(&self, with_party: bool) -> SecondLine {
        if let Some(saved) = self.saved.as_ref().filter(|_| !self.running) {
            return SecondLine::State(saved.state_words(true));
        }
        let roster = match (&self.roster_with_party, with_party) {
            (Some(with_party), true) => with_party.as_str(),
            _ => self.roster.as_str(),
        };
        let mut words = match &self.day {
            Some(day) if roster.is_empty() => day.clone(),
            Some(day) => format!("{day} · {roster}"),
            None => roster.to_owned(),
        };
        let mut strong = Vec::new();
        for (at, (part, is_word)) in self.difficulty.iter().enumerate() {
            let part = if words.is_empty() {
                part.trim_start_matches(" · ").to_owned()
            } else if at == 0 && !part.starts_with(" · ") {
                format!(" · {part}")
            } else {
                part.clone()
            };
            if *is_word {
                strong.push(words.len()..words.len() + part.len());
            }
            words.push_str(&part);
        }
        SecondLine::Words { words, strong }
    }
}

pub enum SecondLine {
    State(String),
    Words {
        words: String,
        strong: Vec<std::ops::Range<usize>>,
    },
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static COMING_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
pub struct Coming {
    pub rows: Vec<ComingItem>,
    pub fault: Option<PlayedFault>,
}

pub struct ComingItem {
    pub key: String,
    pub row: ComingRow,
}

pub enum ComingRow {
    Continue(ContinueRow),
    Fight(FightRow),
    Group(GroupRow, std::sync::Arc<crate::encounter_run::RunGroup>),
    Many(ManyRow),
}

impl ComingRow {
    pub fn name(&self) -> &str {
        match self {
            Self::Continue(row) => &row.name,
            Self::Fight(row) => &row.name,
            Self::Group(row, _) => &row.name,
            Self::Many(row) => &row.name,
        }
    }
}

pub struct ManyRow {
    pub position: usize,
    pub name: String,
    pub paths: Vec<String>,
    pub group: bool,
}

fn many_row(
    position: usize,
    planned: &super::plan::Planned,
    plan: &Plan<'_>,
    group: bool,
) -> ManyRow {
    let paths = match &planned.found {
        Resolved::Many(found) => found
            .iter()
            .map(|target| match *target {
                Target::Fight(at) => plan.fights[at].path.clone(),
                Target::Group(at) => plan.groups[at].path.clone(),
            })
            .collect(),
        Resolved::One(_) | Resolved::None => Vec::new(),
    };
    ManyRow {
        position,
        name: planned.name.clone(),
        paths,
        group,
    }
}

pub struct ContinueRow {
    pub name: String,
    pub second: String,
    pub run: crate::encounter_run::RunTarget,
    pub id: Uuid,
    pub encounter: Option<Uuid>,
}

#[derive(Clone, PartialEq)]
pub(super) struct ComingKey {
    session: Option<Uuid>,
    read: Option<u64>,
    projection: Option<crate::design::memo::Revision>,
    saved_runs: crate::design::memo::Revision,
    open_run: Option<Uuid>,
    arrivals_open: bool,
    open_planned: Option<(usize, String)>,
    refused: Option<(Option<Uuid>, Uuid)>,
}

#[derive(Clone, Copy, Debug)]
pub struct PlanRead(crate::design::memo::Revision);

#[derive(Clone, Copy, Debug)]
pub struct PlanPosition {
    read: PlanRead,
    position: usize,
}

impl PlanRead {
    fn matches(self, projection: &super::plan::PlanProjection) -> bool {
        self.0 == projection.revision
    }

    pub fn at(self, position: usize) -> PlanPosition {
        PlanPosition {
            read: self,
            position,
        }
    }
}

pub struct PlanView {
    pub read: PlanRead,
    pub rows: Vec<(PlanRow, Option<super::RowOrder>)>,
    pub changes: Arc<[super::plan::LogLine]>,
    pub show_changes: bool,
    pub add_blocked: Option<&'static str>,
    pub fight_blocked: Option<String>,
    pub group_blocked: Option<String>,
    pub menus: std::sync::Arc<super::plan::AddNames>,
    pub scene_field: Option<(SceneInput, String)>,
    pub scene_link_error: Option<String>,
    pub scene_focus: bool,
    pub primary_free: bool,
    pub open_run: bool,
    pub fold: Option<(usize, bool)>,
    pub folded: bool,
    pub reveal: Option<String>,
    pub reveal_added: Option<usize>,
    pub reveal_open: Option<String>,
}

#[derive(Clone, Debug)]
pub enum SceneEdit {
    Words(String),
    LinkFailed(String),
    Add,
    Close,
}

pub enum FightBlockView {
    Fault(Box<crate::design::outcome::plain::PlainLine<()>>),
    Ended {
        cells: Vec<super::plan::FightCell>,
        path: Option<PathBuf>,
        log: Option<Vec<String>>,
    },
}

#[derive(Clone, Debug)]
pub enum SceneCommand {
    Tick,
    Remove,
    Start(usize),
    Log(usize),
}

#[derive(Clone, Debug)]
pub enum PlanAct {
    Add(crate::timeline::Kind),
    PlanRest(&'static str),
    OpenScene,
    Scene(SceneInput, SceneEdit),
    NewFight,
    NewGroup,
    ToggleEvent(String),
    TogglePlanned(PlanPosition, String),
    RemoveEvent(String),
    AddToNotes(String, String),
    StartFight(String),
    Resume(crate::encounter_run::RunTarget),
    ContinueFight(crate::encounter_run::RunTarget),
    DeleteRun(crate::encounter_run::RunTarget),
    RemoveFight(PlanPosition, String),
    EditEncounter(Uuid),
    RemoveGroup(PlanPosition, String),
    EditGroup(String),
    AddToFight(Uuid),
    OnScene(PlanPosition, SceneCommand),
    ShowChanges(bool),
    AddRewards(super::RewardOffer),
    BackToRun,
    ReadEntry(Uuid),
    OpenEventOnTimeline(String),
    RestRuling(String, bool),
    RollForEncounters(String),
    Travel(String, crate::timeline::checks::Act),
    SceneFold(bool),
    FightLog,
    WholeRun(PathBuf),
    Move(super::PlanMove),
}

impl ManyRow {
    pub fn remove_blocked(&self, group_blocked: &Option<String>) -> Option<String> {
        group_blocked.clone().filter(|_| self.group)
    }

    pub fn words(&self) -> String {
        format!("{} files match:", self.paths.len())
    }
}

impl Sessions {
    pub fn gv_plan_count(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> usize {
        let projection = self.plan_projection(book, self.selected, plan, index);
        projection.events_here
            + projection.planned.len()
            + projection.planned_groups.len()
            + projection.scene_count
    }

    pub fn gv_plan(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> PlanView {
        let session = self.selected;
        if self.deletion_folder.is_some() && self.deletion_folder != self.folder {
            self.deleted_run = Default::default();
            self.deletion_folder = None;
        }
        self.scenes.end_what_changed(self.draft.as_ref());
        self.follow_plan_line();
        self.rewards.see(self.draft.as_ref(), session, book);
        let projection = self.plan_projection(book, session, plan, index);
        let scenes_only =
            projection.events_here == 0 && projection.items.len() == projection.scene_count;
        let (folded, fold_line) = if scenes_only {
            (false, false)
        } else {
            self.scene_fold(projection.scene_count)
        };
        let reveal = self.row_reveal.take().map(|(id, _, _)| id);
        let mut reveal_open = None;
        let days = &projection.days;
        let mut rows = Vec::new();
        let movable = &projection.movable;
        let events_move = book.unreadable().is_none();
        let shape = book.shape();
        for &at in shape.of_session(session) {
            let event = &book.events()[at];
            splat_session_records::walks::walked(1);
            let day = days.get(at).copied().unwrap_or(0);
            let label = event.label(day);
            let open = self.open_event.as_ref() == Some(&event.id);
            let status = book.fight_status(event, plan.saved_runs);
            let running = matches!(status, crate::timeline::FightStatus::Live(_));
            let file = match status {
                crate::timeline::FightStatus::Saved(row) => Some(row),
                _ => None,
            };
            let saved = file
                .filter(|row| row.standing == crate::encounter_run::Standing::Unfinished)
                .cloned();
            let ended = file
                .filter(|row| row.standing == crate::encounter_run::Standing::Ended)
                .and_then(|row| row.id);
            let saved_fight = event
                .run
                .and_then(|run| plan.fight_of_run.get(&run))
                .map(|&at| plan.fights[at].path.clone());
            let warning = crate::timeline::time_warning(event).filter(|_| event.run.is_none());
            let own = event.facts("");
            let facts = [
                (event.kind != crate::timeline::Kind::Day && day > 0).then(|| format!("Day {day}")),
                (!own.is_empty()).then_some(own),
                warning.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let summary = if event.run.is_some() {
                status.summary(projection.continues == Some(at))
            } else {
                event.result.trim().to_owned()
            };
            let restores =
                (event.kind == crate::timeline::Kind::LongRest && saved.is_none() && !running)
                    .then(|| crate::timeline::page::long_rest_status(event.restores));
            if open && std::mem::take(&mut self.reveal_event) {
                reveal_open = Some(event.id.clone());
            }
            let details = open.then(|| EventDetails {
                title: event.title.clone(),
                place: event.place.clone(),
                fight: event.run.is_some(),
                running,
                rest: (event.kind == crate::timeline::Kind::LongRest).then_some(event.restores),
                journey: event.run.is_none() && crate::timeline::checks::shown(event),
            });
            let mover = events_move.then(|| (super::Mover::Event(event.id.clone()), label.clone()));
            let row = PlanRow::Event(EventRow {
                kind: event.kind,
                id: event.id.clone(),
                icon: crate::timeline::kind_icon(event.kind),
                label,
                facts,
                summary,
                warning,
                restores,
                open,
                running,
                saved,
                saved_fight,
                ended,
                offer: ended.zip(session).and_then(|(run, note)| {
                    let mut offer = self.plan_offer(note, &event.id, run, book)?;
                    offer.file = file.map(|row| row.target());
                    Some(Box::new(offer))
                }),
                linked: projection.linked.contains(&event.id),
                reference: (!running && event.run.is_none())
                    .then(|| crate::timeline::reference(event, day)),
                rolls: crate::timeline::checks::offered(event, plan.tables),
                details,
            });
            rows.push((row, mover));
        }
        let added = self.scenes.reveal_added.take().is_some_and(|revision| {
            self.draft
                .as_ref()
                .is_some_and(|draft| draft.revision() == revision)
        });
        let mut reveal_added = None;
        use super::plan::PlanItem;
        for &item in &projection.items {
            let (planned, row) = match item {
                PlanItem::Scene { line, slot } => {
                    if folded {
                        continue;
                    }
                    let scene = projection.model.scene(line);
                    let mover = movable.contains(&scene.task.at).then(|| {
                        (
                            super::Mover::Item {
                                at: scene.task.at,
                                line: scene.task.line.clone(),
                            },
                            scene.name.clone(),
                        )
                    });
                    if added {
                        reveal_added = Some(rows.len());
                    }
                    let row = PlanRow::Scene(SceneRow {
                        name: scene.name.clone(),
                        nested: scene.nested,
                        task: scene.task.clone(),
                        slot,
                        line,
                        done: scene.task.done,
                        words: scene.task.words.clone(),
                        detail: scene.detail.clone(),
                        not_found: scene.not_found,
                        fights: scene
                            .fights
                            .iter()
                            .filter(|_| book.open_id().is_none())
                            .map(|(_, label)| label.clone())
                            .collect(),
                        logs: scene
                            .logs
                            .iter()
                            .filter(|_| scene.task.done)
                            .map(|(_, name)| name.clone())
                            .collect(),
                    });
                    rows.push((row, mover));
                    continue;
                }
                PlanItem::Fight(position) => {
                    let planned = &projection.planned[position];
                    (planned, self.planned_line(position, planned, plan, session))
                }
                PlanItem::Group(position) => {
                    let planned = &projection.planned_groups[position];
                    let row =
                        match &planned.found {
                            Resolved::One(Target::Group(at)) => Some(PlanRow::Group(
                                self.group_row(position, &plan.groups[*at], plan, session),
                            )),
                            Resolved::Many(_) => {
                                Some(PlanRow::Many(many_row(position, planned, plan, true)))
                            }
                            Resolved::One(Target::Fight(_)) | Resolved::None => None,
                        };
                    (planned, row)
                }
            };
            if let Some(row) = row {
                if added && planned.at.is_some() {
                    reveal_added = Some(rows.len());
                }
                let mover = planned
                    .at
                    .filter(|at| movable.contains(at))
                    .zip(planned.link.as_ref())
                    .map(|(at, link)| {
                        (
                            super::Mover::Item {
                                at,
                                line: link.words.clone(),
                            },
                            match &row {
                                PlanRow::Fight(fight) => fight.name.clone(),
                                PlanRow::Group(group) => group.name.clone(),
                                _ => planned.name.clone(),
                            },
                        )
                    });
                rows.push((row, mover));
            }
        }
        PlanView {
            read: PlanRead(projection.revision),
            rows: super::plan_order::orders(session, rows),
            changes: Arc::clone(&projection.model.changes),
            show_changes: self.scenes.show_changes,
            add_blocked: book
                .unreadable()
                .is_some()
                .then_some("The timeline file must be repaired first."),
            fight_blocked: plan.blocked.map(str::to_owned),
            group_blocked: plan.group_blocked.map(str::to_owned),
            menus: std::sync::Arc::clone(self.add_names.get_or(plan.fights_revision, || {
                std::sync::Arc::new(super::plan::AddNames::new(plan))
            })),
            scene_field: self
                .scene_drafts
                .field(session)
                .map(|(input, words)| (input, words.to_owned())),
            scene_link_error: self.scenes.link_error.clone(),
            scene_focus: std::mem::take(&mut self.scenes.focus_now),
            primary_free: !self.asks_to_record,
            open_run: book.open_id().is_some(),
            fold: fold_line.then_some((projection.scene_count, folded)),
            folded,
            reveal,
            reveal_added,
            reveal_open,
        }
    }

    fn expanded_row(&self, session: Option<Uuid>) -> Option<&(usize, String)> {
        self.open_planned
            .get(&session.filter(|_| session == self.selected)?)
    }

    fn planned_line(
        &self,
        position: usize,
        planned: &super::plan::Planned,
        plan: &Plan<'_>,
        session: Option<Uuid>,
    ) -> Option<PlanRow> {
        match &planned.found {
            Resolved::One(Target::Fight(at)) => Some(PlanRow::Fight(self.fight_row(
                position,
                &plan.fights[*at],
                plan,
                planned.day.clone(),
                session,
            ))),
            Resolved::Many(_) => Some(PlanRow::Many(many_row(position, planned, plan, false))),
            Resolved::One(Target::Group(_)) | Resolved::None => None,
        }
    }

    fn fight_row(
        &self,
        position: usize,
        fight: &crate::encounters::PlanFight,
        plan: &Plan<'_>,
        day: Option<String>,
        session: Option<Uuid>,
    ) -> FightRow {
        let running = plan.open_encounter == Some(fight.id);
        let saved = fight.saved.clone();
        let open = self
            .expanded_row(session)
            .is_some_and(|(at, path)| *at == position && path == &fight.path);
        FightRow {
            members: if open {
                fight
                    .summary
                    .members
                    .iter()
                    .map(|member| member.words())
                    .collect()
            } else {
                Vec::new()
            },
            position,
            name: fight.name.clone(),
            path: fight.path.clone(),
            id: fight.id,
            roster: crate::difficulty::Summary {
                party: 0,
                members: fight.summary.members.clone(),
                facts: fight.summary.facts.clone(),
            }
            .text(),
            roster_with_party: (fight.summary.party > 0).then(|| fight.summary.text()),
            difficulty: fight.difficulty.parts().unwrap_or_default(),
            running,
            saved,
            open,
            day,
        }
    }

    fn group_row(
        &self,
        position: usize,
        group: &crate::encounter_run::RunGroup,
        plan: &Plan<'_>,
        session: Option<Uuid>,
    ) -> GroupRow {
        let refused = plan
            .group_blocked
            .filter(|_| self.plan_group_refused == Some((session, group.id)))
            .map(str::to_owned);
        let open = self
            .expanded_row(session)
            .is_some_and(|(at, path)| *at == position && path == &group.path);
        GroupRow {
            id: group.id,
            join_blocked: group.blocked_for(plan.arrivals_source),
            members: open.then(|| {
                group
                    .members
                    .iter()
                    .map(|member| format!("{} × {}", member.count, member.entry.name))
                    .collect()
            }),
            position,
            name: group.name.clone(),
            path: group.path.clone(),
            summary: group.summary(),
            edit_word: if group.warnings.is_empty() {
                "Edit"
            } else {
                "Edit group"
            },
            joins_fight: plan.arrivals_open && !group.members.is_empty(),
            warnings: group
                .warnings
                .iter()
                .map(|warning| {
                    crate::design::outcome::fault_words(warning)
                        .as_str()
                        .to_owned()
                })
                .collect(),
            problems: group
                .own_problems()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            refused,
        }
    }

    pub fn gv_played(&mut self) -> Option<Uuid> {
        match self.played_session() {
            super::Played::Session(played) => Some(played),
            _ => None,
        }
    }

    pub(super) fn played_draft(&self, played: Uuid) -> Option<&super::Draft> {
        self.draft
            .as_ref()
            .filter(|_| self.selected == Some(played))
    }

    pub(super) fn load_played_plan(&mut self, played: Uuid) {
        let notes = self.notes.revision();
        if !self
            .played_plan
            .as_ref()
            .is_some_and(|read| read.is(played, notes))
        {
            #[cfg(any(test, feature = "test-support"))]
            COMING_WORK.with(|work| work.set(work.get() + 1));
            let files = self
                .notes
                .iter()
                .find(|note| note.id == played)
                .map(|note| (note.path.clone(), note.also.clone()));
            self.played_reads += 1;
            let reads = self.played_reads;
            let root = self.campaign_root();
            self.played_plan = files.map(|(path, also)| {
                super::plan::PlayedPlan::read(played, notes, (&path, &also, root), reads)
            });
        }
    }

    pub fn gv_coming(
        &mut self,
        played: Uuid,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> crate::design::memo::Revised<std::sync::Arc<Coming>> {
        let session = Some(played);
        let selected = self.played_draft(played).is_some();
        let source = if selected {
            Ok(Some(self.plan_projection(book, session, plan, index)))
        } else {
            self.load_played_plan(played);
            self.played_plan
                .as_mut()
                .map(|read| read.project(book, plan, index))
                .transpose()
        };
        let key = ComingKey {
            session,
            read: (!selected)
                .then(|| {
                    self.played_plan
                        .as_ref()
                        .map(super::plan::PlayedPlan::revision)
                })
                .flatten(),
            projection: source
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|plan| plan.revision),
            saved_runs: plan.saved_runs_revision,
            open_run: book.open_id(),
            arrivals_open: plan.arrivals_open,
            open_planned: self.expanded_row(session).cloned(),
            refused: self.plan_group_refused.filter(|(at, _)| *at == session),
        };
        if let Some((kept, coming)) = &self.coming
            && *kept == key
        {
            return coming.clone();
        }
        #[cfg(any(test, feature = "test-support"))]
        COMING_WORK.with(|work| work.set(work.get() + 1));
        let projection = match source {
            Ok(Some(projection)) => projection,
            Ok(None) => return self.keep_coming(key, Coming::default()),
            Err(fault) => {
                return self.keep_coming(
                    key,
                    Coming {
                        rows: Vec::new(),
                        fault: Some(fault),
                    },
                );
            }
        };
        let mut rows = Vec::new();
        if let Some(event) = projection.continues.and_then(|at| book.events().get(at))
            && let Some(run) = event.run
            && event.run != book.open_id()
        {
            let saved = Resolved::from_matches(plan.saved_runs.with_id(run));
            let row = match saved {
                Resolved::One(saved) => (saved.standing == crate::encounter_run::Standing::Ended)
                    .then(|| {
                        ComingRow::Continue(ContinueRow {
                            name: event.title.clone(),
                            second: crate::timeline::FightStatus::Saved(saved).summary(true),
                            run: saved.target(),
                            id: run,
                            encounter: Some(saved.source).filter(|source| {
                                index.is_some_and(|index| {
                                    index
                                        .position(*source)
                                        .is_some_and(|at| index.items[at].entry.kind == "encounter")
                                })
                            }),
                        })
                    }),
                Resolved::Many(saved) => Some(ComingRow::Many(ManyRow {
                    position: 0,
                    name: event.title.clone(),
                    paths: saved
                        .into_iter()
                        .map(|saved| saved.path.display().to_string())
                        .collect(),
                    group: false,
                })),
                Resolved::None => None,
            };
            if let Some(row) = row {
                rows.push(ComingItem {
                    key: format!("continue-{run}"),
                    row,
                });
            }
        }
        use super::plan::PlanItem;
        for &item in &projection.items {
            let (kind, planned, row) = match item {
                PlanItem::Scene { .. } => continue,
                PlanItem::Fight(position) => {
                    let planned = &projection.planned[position];
                    let row = match self.planned_line(position, planned, plan, session) {
                        Some(PlanRow::Fight(row)) => ComingRow::Fight(row),
                        Some(PlanRow::Many(row)) => ComingRow::Many(row),
                        _ => continue,
                    };
                    ("fight", planned, row)
                }
                PlanItem::Group(position) => {
                    let planned = &projection.planned_groups[position];
                    let row = match &planned.found {
                        Resolved::One(Target::Group(at)) => {
                            let group = &plan.groups[*at];
                            ComingRow::Group(
                                self.group_row(position, group, plan, session),
                                group.clone(),
                            )
                        }
                        Resolved::Many(_) => {
                            ComingRow::Many(many_row(position, planned, plan, true))
                        }
                        Resolved::One(Target::Fight(_)) | Resolved::None => continue,
                    };
                    ("group", planned, row)
                }
            };
            rows.push(ComingItem {
                key: format!("{kind}-{}", planned.name.to_lowercase()),
                row,
            });
        }
        self.keep_coming(key, Coming { rows, fault: None })
    }

    fn keep_coming(
        &mut self,
        key: ComingKey,
        coming: Coming,
    ) -> crate::design::memo::Revised<std::sync::Arc<Coming>> {
        let coming = crate::design::memo::Revised::new(std::sync::Arc::new(coming));
        self.coming = Some((key, coming.clone()));
        coming
    }

    pub fn gv_fight_log_open(&self) -> bool {
        self.show_fight_log
    }

    pub fn gv_plan_current(
        &mut self,
        read: PlanRead,
        book: &Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> bool {
        read.matches(&self.plan_projection(book, self.selected, plan, index))
    }

    pub fn gv_fold_measure(
        &mut self,
        folded: bool,
        viewport: f32,
        closed: f32,
        scenes: f32,
    ) -> bool {
        self.note_fold_measure(folded, viewport, closed, scenes)
    }

    pub fn gv_fight_block(
        &mut self,
        book: &Book,
        plan: &Plan<'_>,
    ) -> Option<(String, FightBlockView)> {
        let open = self.open_event.clone()?;
        let event = book.events().get(book.position(&open)?)?;
        let run = event.run?;
        if book.open_id() == Some(run) {
            return None;
        }
        self.keep_fight(run, plan);
        let fight = self.fight.as_ref()?;
        let view = match &fight.result {
            Err(fault) => FightBlockView::Fault(Box::new(super::plan::fight_fault_line(fault))),
            Ok(summary) => FightBlockView::Ended {
                cells: super::plan::fight_cells(summary, plan.party),
                path: fight.path(),
                log: self.show_fight_log.then(|| summary.log.clone()),
            },
        };
        Some((open, view))
    }

    pub fn gv_plan_footer(
        &mut self,
        frame: &PaneFrame,
        book: &mut Book,
        plan: &Plan<'_>,
    ) -> Vec<FooterLine> {
        let messages = self.plan_footer_messages(frame, book, plan);
        messages.into_plain()
    }

    pub fn gv_plan_press(&mut self, press: FooterPress, book: &mut Book, plan: &Plan<'_>) {
        if let Some(rewards) = self.plan_footer_press(press) {
            self.do_rewards_act(rewards, book, plan);
        }
    }

    pub fn gv_travel(
        &mut self,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Option<TravelView> {
        let open = self.open_event.clone()?;
        let (at, start) = self.journey_start(book, Some(&open));
        let at = at?;
        let event = &book.events()[at];
        if event.run.is_some()
            || !crate::timeline::checks::shown(event)
            || !event.is_in(self.selected)
        {
            return None;
        }
        let length = event.duration.clone();
        let help = crate::timeline::checks::span(start, &length).or_else(|| {
            crate::timeline::read_duration(&length)
                .is_none()
                .then(|| crate::timeline::LENGTH_HELP.to_owned())
        });
        let projection = self.plan_projection(book, self.selected, plan, index);
        let coming = projection
            .planned
            .iter()
            .chain(&projection.planned_groups)
            .filter_map(|planned| planned.found.one().copied())
            .collect();
        Some(TravelView {
            id: open,
            length,
            help,
            focus_length: std::mem::take(&mut self.travel.focus_length),
            plan: super::plan::JourneyPlan {
                targets: plan.targets.clone(),
                coming,
            },
        })
    }

    pub fn gv_travel_block(&mut self) -> &mut crate::timeline::checks::State {
        &mut self.travel.block
    }

    pub fn gv_scene_words(&self, input: SceneInput) -> Option<&str> {
        let (current, words) = self.scene_drafts.field(self.selected)?;
        (input == current).then_some(words)
    }

    pub fn gv_plan_act(
        &mut self,
        act: PlanAct,
        book: &mut Book,
        plan: &Plan<'_>,
        index: Option<&crate::lookup::ContentIndex>,
        ctx: &StateContext,
    ) {
        use super::plan::{RewardsAct, SceneAct};
        let session = self.selected;
        let resolve = |this: &mut Self, book: &Book, row: PlanPosition| {
            let projection = this.plan_projection(book, session, plan, index);
            row.read
                .matches(&projection)
                .then_some((projection, row.position))
        };
        match act {
            PlanAct::Add(kind) => {
                if book.unreadable().is_some() {
                    return;
                }
                let id = book.add(kind, session);
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.record_plan_add(&id, book, plan.saved_runs);
            }
            PlanAct::PlanRest(words) => {
                self.scene_act(SceneAct::Reminder(words.to_owned()), session);
            }
            PlanAct::OpenScene => {
                if let Some(id) = session {
                    self.scene_drafts.open(id);
                    self.scenes.link_error = None;
                    self.scenes.focus_now = true;
                }
            }
            PlanAct::Scene(input, edit) => {
                let Some(words) = self.gv_scene_words(input) else {
                    return;
                };
                match edit {
                    SceneEdit::Words(words) => {
                        self.scene_drafts.set_words(words);
                        self.scenes.link_error = None;
                    }
                    SceneEdit::LinkFailed(error) => self.scenes.link_error = Some(error),
                    SceneEdit::Add => {
                        let typed = words.trim();
                        if !typed.is_empty() {
                            self.scene_act(SceneAct::Add(typed.to_owned()), session);
                        }
                    }
                    SceneEdit::Close => {
                        self.scene_drafts.park();
                        self.scenes.link_error = None;
                    }
                }
            }
            PlanAct::NewFight => self.wants_new_fight = true,
            PlanAct::NewGroup => {
                self.wants_new_group = true;
                self.group_session = self.selected;
            }
            PlanAct::ToggleEvent(id) => self.toggle_plan_event(id),
            PlanAct::TogglePlanned(row, path) => {
                if let Some(id) = session
                    && let Some((_, position)) = resolve(self, book, row)
                {
                    let row = (position, path);
                    if self.open_planned.insert(id, row.clone()) == Some(row) {
                        self.open_planned.remove(&id);
                    }
                }
            }
            PlanAct::RemoveEvent(id) => self.remove_plan_event(&id, book),
            PlanAct::AddToNotes(link, name) => {
                if session.is_some() {
                    self.add_to_note(&link, name);
                }
            }
            PlanAct::StartFight(path) => self.wants_fight = Some(path),
            PlanAct::Resume(target) => self.wants_resume = Some(target),
            PlanAct::ContinueFight(target) => self.wants_continue = Some(target),
            PlanAct::DeleteRun(target) => {
                if target.id.is_some() && target.id == book.open_id() {
                    self.rename_problem = Some("Close this fight first.".into());
                } else if let Some(campaign) = &self.campaign {
                    match target.verify(plan.saved_runs, plan.run_directory.as_deref(), campaign.id)
                    {
                        Ok(row) => self.delete_plan_run(row),
                        Err(why) => self.rename_problem = Some(why),
                    }
                }
            }
            PlanAct::Move(plan_move) => self.move_plan_row(book, plan_move),
            PlanAct::RemoveFight(row, name) => {
                if let Some((projection, position)) = resolve(self, book, row) {
                    self.remove_planned_fight((position, name), &projection.planned);
                } else {
                    self.link_fault(&name, crate::sessions::ActFault::LineChanged);
                }
            }
            PlanAct::EditEncounter(id) => self.wants_edit_encounter = Some(id),
            PlanAct::RemoveGroup(row, name) => {
                let Some((projection, position)) = resolve(self, book, row) else {
                    self.link_fault(&name, crate::sessions::ActFault::LineChanged);
                    return;
                };
                if let Some(row) = projection.planned_groups.get(position) {
                    self.remove_planned_group(name, row, &plan.targets);
                }
            }
            PlanAct::EditGroup(path) => {
                self.wants_group = Some(path);
                self.group_session = self.selected;
            }
            PlanAct::AddToFight(id) => self.wants_arrivals = Some(id),
            PlanAct::ShowChanges(show) => self.scenes.show_changes = show,
            PlanAct::OnScene(row, command) => {
                let Some((projection, line)) = resolve(self, book, row) else {
                    return;
                };
                let Some(scene) = projection.model.scene_at(line) else {
                    return;
                };
                let act = match command {
                    SceneCommand::Tick => SceneAct::Tick(scene.task.clone()),
                    SceneCommand::Remove => {
                        SceneAct::Remove(scene.task.clone(), scene.name.clone())
                    }
                    SceneCommand::Start(at) => {
                        let Some((fight, _)) = scene.fights.get(at) else {
                            return;
                        };
                        SceneAct::StartFight(fight.clone())
                    }
                    SceneCommand::Log(at) => {
                        let Some((id, name)) = scene.logs.get(at) else {
                            return;
                        };
                        SceneAct::AddToLog(
                            *id,
                            name.clone(),
                            super::plan::words_outside_links(&scene.task.words),
                        )
                    }
                };
                self.scene_act(act, session);
            }
            PlanAct::AddRewards(offer) => {
                self.do_rewards_act((RewardsAct::Add(offer), None), book, plan);
            }
            PlanAct::BackToRun => self.wants_back_to_run = true,
            PlanAct::ReadEntry(id) => self.wants_lookup_id = Some(id),
            PlanAct::OpenEventOnTimeline(id) => self.wants_event = Some(id),
            PlanAct::RestRuling(id, restores) => {
                book.set_restores(&id, restores);
            }
            PlanAct::Travel(id, act) => {
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.travel_act(book, session, &id, act, plan);
            }
            PlanAct::SceneFold(folded) => self.press_scene_fold(folded),
            PlanAct::FightLog => self.show_fight_log = !self.show_fight_log,
            PlanAct::WholeRun(path) => self.wants_saved_run = Some(path),
            PlanAct::RollForEncounters(id) => {
                self.row_reveal = Some((id.clone(), 0, ctx.pass()));
                self.travel_act(
                    book,
                    session,
                    &id,
                    crate::timeline::checks::Act::Start,
                    plan,
                );
            }
        }
    }
}
