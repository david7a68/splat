//! Fights: starting one from an encounter, and the saved ones in the run folder.

use super::*;
use crate::encounter_run::notes::ContinueRefusal;
use crate::encounter_run::{
    CarryHp, Participant as Fighter, Phase, PlanPlace, PlannedGroups, Run, RunFolderFault,
    RunTarget, SETUP_HEADING, SavedRunInfo, UnreadKind,
};
use crate::encounter_settings::{Initiative, same_folder};
use crate::file_batch::NoteDeletion;
use snapshot::Again;
use splat::content::list_formats;

pub const START_FIGHT: &str = "Start fight";
pub const RESUME_FIGHT: &str = "Resume fight";
pub const START_ANOTHER_FIGHT: &str = "Start another fight";
pub const DELETE_FIGHT: &str = "Delete the saved fight";
pub const BACK_TO_FIGHT: &str = "Back to fight";
pub const BLOCKED_BY_RUN: &str = "Pause or close the open fight first.";

/// Leave for a run opens it by its file lock, which only a window may take.
pub struct InWindow(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunEntry {
    Open,
    FromSession,
    Return,
}

enum Fight {
    Return,
    Resume(RunTarget),
    New(Participants),
}

struct Participants {
    folder: PathBuf,
    initiative: Initiative,
    rows: Vec<(Fighter, u64)>,
    automatic_hp: Vec<(usize, CarryHp)>,
}

const EMPTY: &str = "Add participants first.";

/// Only the saves with this fight ID matter. A missing original cannot be
/// replaced by choosing one of the other files on the DM's behalf.
fn copy_advice(files: &SavedRuns, id: Uuid, path: &Path) -> String {
    let name = splat_content::file_fault::shown(path);
    let others = files
        .with_id(id)
        .filter(|row| row.path != path)
        .map(|row| splat_content::file_fault::shown(&row.path))
        .collect::<Vec<_>>()
        .join(", ");
    if files.at(path).is_some_and(|row| row.id == Some(id)) {
        format!("Keep {name} here. Move {others} out of this folder and try again.")
    } else {
        format!("{name} no longer holds this fight. Check {others} and put the original file back.")
    }
}

/// The start button of the open encounter, and what stands beside it.
pub struct Start {
    pub word: &'static str,
    fight: Result<Fight, String>,
    /// The longest word it can show, so that it keeps its width.
    pub reserve: &'static str,
    pub hint: &'static str,
    /// `Start another fight`, with why it waits.
    another: Option<Result<Fight, String>>,
    pub run_state: Option<String>,
    pub help: Option<&'static str>,
}

impl Start {
    pub fn blocked(&self) -> Option<&str> {
        self.fight.as_ref().err().map(String::as_str)
    }

    pub fn another(&self) -> Option<Option<&str>> {
        self.another
            .as_ref()
            .map(|choice| choice.as_ref().err().map(String::as_str))
    }
}

impl Encounters {
    pub fn has_run(&self) -> bool {
        self.run.is_some()
    }

    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref()
    }

    /// Read it when Splat has read all that gives the party HP.
    pub fn follow_party(&mut self) {
        if let Some(run) = self.run.as_mut().filter(|_| self.snapshot.is_some()) {
            run.follow_party(&self.carry);
        }
    }

    /// The next event comes after each order that a setup knows.
    pub fn remembered_order(&self) -> u64 {
        let open = self.run.as_ref().map_or(0, Run::party_order);
        open.max(self.saved_files().party_order())
    }

    pub fn run_mut(&mut self) -> Option<&mut Run> {
        self.run.as_mut()
    }

    /// An open fight that a new one cannot close by itself.
    fn run_holds(&self) -> bool {
        let closes = |run: &Run| {
            run.ended()
                && run.closes_without_asking()
                && self.closing_outside_folder(false).is_none()
        };
        self.run.as_ref().is_some_and(|run| !closes(run))
    }

    pub(super) fn start_blocked(&self) -> Option<&'static str> {
        self.run_holds().then_some(BLOCKED_BY_RUN)
    }

    fn close_ended_run(&mut self, active: &Campaign) -> Result<(), String> {
        if self.run_holds() {
            return Err(BLOCKED_BY_RUN.to_owned());
        }
        if let Some(run) = &mut self.run {
            run.close_run()?;
            self.close_shown_run(active, false);
        }
        Ok(())
    }

    pub fn close_shown_run(&mut self, active: &Campaign, pending_forms: bool) {
        let Some(run) = self.run.take() else {
            return;
        };
        let fault = run.remove_untouched_setup(pending_forms);
        let row = run.live_info().filter(|_| !run.ended());
        self.reveal = row.map(|row| Reveal::Row(list::run_row_id(&row.target())));
        drop(run);
        self.read_run_list(active, true);
        if let Some(error) = fault {
            self.fail(error);
        }
    }

    pub fn run_copy_label(&self) -> Option<String> {
        let number = self.run()?.recovery.copy_number;
        (number > 0 && self.saved_runs().open_has_twin()).then(|| format!("Copy {number}"))
    }

    pub fn run_not_saved(&self) -> Option<String> {
        let run = self.run.as_ref().filter(|run| run.needs_save());
        run.map(|run| run.name.clone())
    }

    pub fn saved_files(&self) -> &SavedRuns {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or(SavedRuns::none(), |snapshot| &snapshot.runs.rows)
    }

    /// Whether Splat read each fight of the campaign. None while the first read is on its way.
    pub fn fights_known(&self) -> Option<bool> {
        let Some(snapshot) = &self.snapshot else {
            return (!self.reading.busy()).then_some(false);
        };
        let runs = &snapshot.runs;
        Some(runs.unread.is_none() && runs.unread_files.is_empty())
    }

    pub fn saved_party(&self, run: Uuid) -> Option<splat_campaign::party_hp::Saved<'_>> {
        let saved = self.snapshot.as_ref()?.runs.rows.party(run)?;
        Some((saved.played, &saved.hp))
    }

    pub fn run_directory(&self, active: &Campaign) -> Option<PathBuf> {
        self.snapshot.as_ref()?.runs_directory(active).ok()
    }

    /// Resume and History read one folder. The open fight always writes
    /// to its own file, even after sync changes that setting.
    pub fn closing_outside_folder(&self, pending_forms: bool) -> Option<&Path> {
        let active = self.active.as_ref()?;
        let run = self.run()?;
        let path = run.path_in(active.id)?;
        if run.untouched_setup(pending_forms) {
            return None;
        }
        self.snapshot.as_ref()?;
        run.listed_folder.is_none().then_some(path)
    }

    /// A change can arrive after the last draw, or while a close question is open.
    pub fn review_close(&mut self, pending_forms: bool, reviewed: Option<&Path>) -> bool {
        if let Some(active) = &self.active
            && self.snapshot.as_ref().is_none_or(|snapshot| {
                let path = active.path.join(&snapshot.campaign_path);
                fs::read_to_string(path).ok().as_ref() != Some(&snapshot.campaign_text)
            })
            && let Err(error) = self.read_now()
        {
            self.fail(error);
        }
        // A link can change its destination without an edit to Campaign.md.
        self.share_run_index();
        if let Some(path) = self.closing_outside_folder(pending_forms)
            && Some(path) != reviewed
            && let Some(run) = self.run_mut()
        {
            run.leave_amount();
            run.ask_close();
            return true;
        }
        false
    }

    /// Suggest the fight’s folder without replacing another edit or saving it.
    pub fn suggest_run_folder(&mut self, file: &Path) {
        let kind = crate::encounter_settings::CombatFolder::Runs;
        if !self.folder_unsaved(kind)
            && let Some(active) = &self.active
            && let Some(folder) = file.parent()
        {
            let relative = folder.strip_prefix(&active.path).ok();
            let path = relative
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(folder);
            self.set_folder(kind, &path.to_string_lossy());
        }
    }

    /// The fights that can go on, the latest one first. None while a fight is open.
    pub fn paused_runs(&self) -> impl Iterator<Item = &SavedRunInfo> {
        self.saved_files().paused().filter(|_| !self.has_run())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn paused_run(&self) -> Option<&SavedRunInfo> {
        self.paused_runs().next()
    }

    pub fn run_takes_arrivals(&self) -> bool {
        self.run.as_ref().is_some_and(Run::takes_arrivals)
    }

    pub fn show_arrivals(&mut self, group: Uuid) {
        if let Some(run) = &mut self.run {
            run.show_arrivals();
            run.arrival_offer.requested = Some(group);
        }
    }

    fn install_run(&mut self, mut run: Run, entry: RunEntry) {
        run.hold_file(InWindow(()));
        self.run = Some(run);
        self.share_run_index();
        self.go_to_run = Some(entry);
    }

    /// The campaign list and the open fight can arrive in either order.
    /// Only share the index if both read the same folder for the same campaign.
    fn share_run_index(&mut self) {
        let Some(run) = &mut self.run else { return };
        let listed = self.active.as_ref().and_then(|active| {
            let folder = run.path_in(active.id)?.parent()?;
            let snapshot = self.snapshot.as_ref()?;
            let selected = snapshot.runs_directory(active).ok()?;
            same_folder(folder, &selected).then_some((selected, &snapshot.runs))
        });
        let Some((folder, files)) = listed else {
            run.listed_folder = None;
            run.listed_copies = None;
            return;
        };
        // The index keys observations by the literal path. Keep those of the original
        // folder for saves if the list reads through a different spelling.
        if run.path().and_then(Path::parent) == Some(folder.as_path()) {
            run.run_index = files.index.clone();
        }
        run.listed_folder = Some(folder);
        run.listed_copies = files
            .rows
            .duplicate_reason(run.id())
            .and_then(|_| Some(copy_advice(&files.rows, run.id(), &run.row_path()?)));
    }

    fn open_paused(&mut self, path: &Path, active: &Campaign) -> Result<(), String> {
        let run = Run::open(path, active.id)?;
        self.close_ended_run(active)?;
        self.install_run(run, RunEntry::Open);
        Ok(())
    }

    /// Resume a saved fight, or show an ended one in History.
    pub fn open_saved_run(&mut self, path: &Path, active: &Campaign) {
        let opened = splat_combat::encounter_run::read_saved(path, active.id).and_then(|saved| {
            if matches!(saved.state.phase, Phase::Ended { .. }) {
                self.reveal = Some(Reveal::Run(path.to_owned(), EncounterSection::History));
                return Ok(());
            }
            self.open_paused(path, active)
        });
        if let Err(error) = opened {
            self.fail(error);
        }
    }

    /// Show a paused fight in the list, where the DM can resume it. The open editor waits.
    pub fn show_paused_run(&mut self, path: &Path) {
        self.leave();
        self.reveal = Some(Reveal::Run(path.to_owned(), EncounterSection::Ready));
    }

    pub fn open_duplicate_reason(&self) -> Option<&'static str> {
        let run = self.run()?;
        run.listed_folder.as_ref()?;
        self.saved_files().duplicate_reason(run.id())
    }

    /// Redo replays the original step, but the save and the Timeline may have changed since Undo.
    pub fn take_run_action(
        &mut self,
        id: design::ResultOrder,
        campaigns: &Campaigns,
        timeline: &mut crate::timeline::Book,
    ) -> Option<String> {
        if self.run()?.continue_redo() == Some(id) {
            let reason = self.open_continue_refusal(campaigns).or_else(|| {
                self.run_mut()?
                    .check_continue_timeline(timeline)
                    .map(str::to_owned)
            });
            if reason.is_some() {
                design::acts::tried(id, true, true);
                return reason;
            }
        }
        self.run_mut()?.take_action(id)
    }

    /// The results header already names a copy in the list. Other refusals go under the results.
    /// Return the same reason for a key press away from the results.
    pub fn open_continue_refusal(&mut self, campaigns: &Campaigns) -> Option<String> {
        let problem = self.check_open_continue(campaigns.active_campaign().as_ref());
        let reason = problem.as_ref().map(|problem| problem.reason().to_owned());
        let named = self.open_duplicate_reason().is_some();
        if let Some(run) = self.run_mut() {
            run.continue_refusal = problem.filter(|_| !named);
        }
        reason
    }

    /// The open fight can have newer saves than its row. Its ID must still name just its own file.
    fn check_open_continue(&mut self, active: Option<&Campaign>) -> Option<ContinueRefusal> {
        self.share_run_index();
        let run = self.run()?;
        let id = run.id();
        let place = active.and_then(|c| Some((c, run.path_in(c.id)?.to_owned())));
        let Some((active, path)) = place else {
            return Some(ContinueRefusal::Message(
                Tone::Warning,
                "Open the campaign that holds this fight.".into(),
            ));
        };
        let mut own;
        let (files, path) = if run.listed_folder.is_some() {
            // The list keeps its original campaign path while the fight is open.
            self.read_runs_again(&self.active.clone()?);
            (&self.snapshot.as_ref()?.runs, self.run()?.row_path()?)
        } else {
            // The open fight keeps its own file observations until the list covers it.
            own = snapshot::Runs {
                index: run.run_index.clone(),
                ..Default::default()
            };
            let folder = Ok(path.parent()?.to_owned());
            own.read(active, folder, Again::Changes { written: false });
            (&own, path)
        };
        if let Some(why) = files.unread.as_ref().or(files.missing.as_ref()) {
            return Some(ContinueRefusal::Message(
                Tone::Error,
                why.open_fight_message(),
            ));
        }
        if files.rows.duplicate_on_disk(id) {
            return Some(ContinueRefusal::Copies(copy_advice(&files.rows, id, &path)));
        }
        if let Some(bad) = files
            .unread_files
            .get(&path)
            .filter(|file| file.kind != UnreadKind::Foreign)
        {
            let why = bad.detail.trim_end_matches('.');
            return Some(ContinueRefusal::Message(
                Tone::Error,
                format!("{why}. Fix the file and try again."),
            ));
        }
        if files.rows.at(&path).is_some_and(|row| row.id == Some(id)) {
            return None;
        }
        let name = splat_content::file_fault::shown(&path);
        let why = format!("{name} no longer holds this fight. Put the original file back.");
        Some(ContinueRefusal::Message(Tone::Warning, why))
    }

    /// Open an ended fight and ask to take its end away.
    pub(super) fn continue_saved_run(&mut self, target: &RunTarget, active: &Campaign) {
        if !self.is_open(target) {
            if self.has_run() {
                return self.fail(BLOCKED_BY_RUN);
            }
            match Run::open(&target.path, active.id) {
                Ok(run) => self.install_run(run, RunEntry::Open),
                Err(error) => return self.fail(error),
            }
        } else if let Some(problem) = self.check_open_continue(Some(active)) {
            return self.fail(problem.words());
        } else {
            self.go_to_run = Some(RunEntry::Return);
        }
        if self.run.as_ref().is_some_and(Run::ended) {
            self.asks.push(Ask::ContinueRun);
        }
    }

    /// Whether the act that opened a fight asks to take its end away. The caller does it now.
    pub fn take_continue(&mut self) -> bool {
        let asks = self.asks.len();
        self.asks.retain(|ask| !matches!(ask, Ask::ContinueRun));
        self.asks.len() < asks
    }

    /// A saved window names a fight as well as its last path. A sync or rename can
    /// leave a different fight there, even with the same encounter and title.
    pub fn restore_owned_run(&mut self, path: &Path, owner: Uuid, campaign: &Campaign) {
        if self.run.is_some() {
            return;
        }
        let error = match Run::open(path, campaign.id) {
            Ok(run) if run.id() == owner => return self.install_run(run, RunEntry::Open),
            Ok(_) => {
                let name = splat_content::file_fault::shown(path);
                format!("{name} now holds a different fight.")
            }
            Err(error) => error,
        };
        // The first campaign read must keep this warning and find the row by ID.
        if self.active.is_none() {
            self.change_campaign(Some(campaign.clone()));
        }
        self.missed_fight = Some(owner);
        self.fail(format!(
            "The last open fight did not reopen. {error} Check the saved fights in Encounters."
        ));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_run(&mut self, path: &Path, campaign: &Campaign) {
        let owner = splat_combat::encounter_run::read_saved(path, campaign.id)
            .unwrap()
            .id;
        self.restore_owned_run(path, owner, campaign);
    }

    /// Whether the open fight and the one shown in History can go on, by the timeline.
    pub fn follow_continue_rule(&mut self, timeline: &crate::timeline::Book) {
        let ended = self.run.as_ref().filter(|run| run.ended()).map(Run::id);
        let key = (
            timeline.changes(),
            ended,
            self.history_shown,
            timeline.conflict(),
        );
        if self.continue_key != Some(key) {
            let rule = |id| {
                if timeline.conflict() {
                    return Some(crate::encounter_run::CONTINUE_DISK_CHANGED);
                }
                let readable = timeline.unreadable().is_none();
                crate::encounter_run::continue_blocked(timeline.events(), readable, id)
            };
            if let Some(run) = self.run.as_mut().filter(|run| run.ended()) {
                run.continue_blocked = rule(run.id());
            }
            self.history_blocked = self.history_shown.and_then(rule);
            self.continue_key = Some(key);
        }
    }

    /// Why the ended fight shown in History cannot go on.
    pub fn show_history(&mut self, run: Option<Uuid>) -> Option<&'static str> {
        self.history_shown = run;
        self.history_blocked
    }

    pub fn tick_sync(
        &mut self,
        ctx: &StateContext,
        login: Option<&crate::auth::Login>,
        active: Option<&Campaign>,
        party: &mut Party,
    ) {
        if let Some(run) = &mut self.run {
            let linked = active.and_then(|c| c.dndbeyond_campaign_id.as_deref());
            for record in run.tick_sync(ctx, login, linked) {
                party.take_read(record);
            }
            let reader = &party.reader;
            run.confirm_spends(|id| {
                reader.online_ids.contains(id)
                    && reader
                        .sheet(id)
                        .is_some_and(|sheet| !sheet.initial.inspiration)
            });
            run.autosave();
        }
    }

    pub fn run_reads(&mut self, planned: PlannedGroups) {
        let Some(run) = &mut self.run else {
            return;
        };
        if let Some(snapshot) = &self.snapshot
            && !run.reads_from(snapshot.revision)
        {
            run.link_saved_npcs(|id| {
                snapshot
                    .catalogue
                    .entries
                    .get(&id)
                    .is_some_and(|note| note.entry.kind == "world")
            });
            run.set_reads(snapshot.revision, snapshot.groups.shared(), &snapshot.scale);
            run.creatures = Arc::clone(snapshot.run_creatures());
            run.party = Some(Arc::clone(snapshot.run_party()));
            let template = snapshot.templates.first_with_id(run.source);
            let source = template.zip(self.active.as_ref());
            run.set_roster(
                source.map(|(template, campaign)| (campaign.path.clone(), template.path.clone())),
                &snapshot.known_names,
            );
        }
        run.planned = planned;
    }

    // The run folder.

    pub fn run_folder_fault(&self) -> Option<String> {
        let unread = self.snapshot.as_ref()?.runs.unread.as_ref();
        unread.map(RunFolderFault::message)
    }

    pub fn read_runs_again(&mut self, active: &Campaign) {
        self.read_run_list(active, false);
    }

    pub(super) fn read_run_list(&mut self, active: &Campaign, written: bool) {
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.read_runs(active, Again::Changes { written });
        }
        self.note_run_folder();
    }

    /// A folder that held runs in this session and is gone now is a fault.
    pub(super) fn note_run_folder(&mut self) {
        let campaign = self.active.as_ref().map(|campaign| campaign.id);
        if let Some(snapshot) = &mut self.snapshot {
            if let Some(run) = &mut self.run {
                run.continue_refusal = None;
            }
            let runs = &mut snapshot.runs;
            if campaign.is_some()
                && self.runs_known == campaign
                && let Some(error) = runs.missing.take()
            {
                runs.unread = Some(error);
            }
            if !runs.rows.is_empty() || !runs.unread_files.is_empty() || runs.unread.is_some() {
                self.runs_known = campaign;
            }
        }
        self.share_run_index();
        self.note_run_facts();
    }

    pub(super) fn follow_run_folder(&mut self) {
        let copied = self.run.as_mut().and_then(|run| run.copied.take());
        let copied = copied.is_some_and(|seen| seen.holds());
        let changed = |snapshot: &Snapshot| !snapshot.runs.seen.holds();
        if (copied || self.snapshot.as_ref().is_some_and(changed))
            && let Some(active) = self.active.clone()
        {
            self.read_run_list(&active, copied);
        }
    }

    pub fn saved_runs_revision(&self) -> Revision {
        self.run_facts.revision()
    }

    pub(super) fn note_run_facts(&mut self) {
        self.run_facts.set((
            self.snapshot
                .as_ref()
                .map(|snapshot| snapshot.runs.read.revision()),
            self.run.as_ref().map(Run::keeps_saved_hp),
        ));
    }

    // Starting.

    pub fn open_run_is(&self, row: &SavedRunInfo) -> bool {
        let open = self.run.as_ref().and_then(Run::live_info);
        open.is_some_and(|open| open.covers(row))
    }

    /// The same indexed answer for the plan, a tile and the ledger. A waiting draft
    /// owns its roster. A paused fight owns its participants independently of the note.
    pub fn fight_blocked(&self, id: Uuid, resume: Option<&RunTarget>) -> Option<String> {
        if let Some(target) = resume {
            return self.resume_blocked(target, false);
        }
        if let Some(editor) = self.editor(id).filter(|open| open.draft.is_some()) {
            return self.new_fight(editor).err();
        }
        let template = self.snapshot.as_ref()?.templates.first_with_id(id)?;
        self.saved_blocked(template)
    }

    pub fn initiative_blocked(&self) -> Option<&str> {
        self.snapshot
            .as_ref()?
            .options
            .initiative()
            .err()
            .map(|fault| fault.reason.as_str())
    }

    fn fight_setup(&self) -> Result<(PathBuf, &Initiative), String> {
        if let Some(reason) = self.plan_blocked() {
            return Err(reason.into());
        }
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let initiative = snapshot
            .options
            .initiative()
            .map_err(|fault| fault.reason.clone())?;
        let folder = snapshot.runs_directory(self.active.as_ref().ok_or(STILL_READING)?)?;
        Ok((folder, initiative))
    }

    pub(super) fn saved_blocked(&self, template: &Template) -> Option<String> {
        self.fight_setup()
            .err()
            .or_else(|| template.start_blocked().map(str::to_owned))
    }

    pub fn resume_blocked(&self, target: &RunTarget, file_named: bool) -> Option<String> {
        if let Some(reason) = self.plan_blocked() {
            return Some(reason.into());
        }
        let runs = self.saved_files();
        let id = target.id?;
        if runs.unique(id).is_some() {
            return None;
        }
        if file_named && let Some(why) = target.duplicate_reason(runs) {
            return Some(why.to_owned());
        }
        let directory = self.run_directory(self.active.as_ref()?)?;
        runs.resolve(&directory, id).err().map(|why| why.message())
    }

    pub fn unplanned_blocked(&self, fight: &crate::world::StartFight) -> Option<String> {
        let party = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.party().next().is_some());
        self.fight_setup()
            .err()
            .or_else(|| (!party && fight.creature.is_none()).then(|| EMPTY.to_owned()))
    }

    fn check_draft(&self, editor: &Open, draft: &Encounter, new: bool) -> Result<(), String> {
        if editor.creature.as_ref().is_some_and(CreatureDraft::dirty) {
            return Err(BLOCKED_BY_CREATURE.into());
        }
        if !new && !draft.dirty(self.snapshot.as_ref()) {
            return Ok(());
        }
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        if let Some(fault) = draft.fault(snapshot) {
            return Err(fault.words);
        }
        Ok(())
    }

    fn new_fight(&self, editor: &Open) -> Result<Fight, String> {
        let draft = editor.draft.as_ref().ok_or(STILL_READING)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let (folder, initiative) = self.fight_setup()?;
        self.check_draft(editor, draft, true)?;
        if draft.rows.is_empty() {
            return Err(EMPTY.into());
        }
        let mut rows = Vec::new();
        let mut placed = 0;
        let mut automatic_hp = Vec::new();
        for (index, row) in draft.rows.iter().enumerate() {
            let named = |words| format!("Row {} ({}): {words}", index + 1, row.name(snapshot));
            let none = Mapping::new();
            let initial = snapshot
                .starting(row, draft.more.combat_sync)
                .unwrap_or(&none);
            let fighter = snapshot.fighter(row, initial).map_err(named)?;
            let count = row.number();
            let end = placed + usize::try_from(count.max(1)).unwrap_or(1);
            if !initial.contains_key("hp") && crate::encounter_run::is_player(&fighter) {
                let take = if initial.contains_key("temporary_hp") {
                    CarryHp::HpOnly
                } else {
                    CarryHp::Both
                };
                automatic_hp.extend((placed..end).map(|index| (index, take)));
            }
            placed = end;
            rows.push((fighter, count));
        }
        Ok(Fight::New(Participants {
            folder,
            initiative: initiative.clone(),
            rows,
            automatic_hp,
        }))
    }

    pub fn start_button(&self) -> Option<Start> {
        self.start_of(&self.open, &self.saved_runs())
    }

    // Lists use the last read. The act reads the files again before it writes anything.
    pub(super) fn start_of(&self, editor: &Open, runs: &SavedRuns) -> Option<Start> {
        let draft = editor.draft.as_ref()?;
        let run = self.run.as_ref();
        let paused = runs.unfinished_of(draft.id);
        let open = paused.is_some_and(|run| self.open_run_is(run));
        let setup = open && run.is_some_and(|run| matches!(run.state().phase, Phase::Setup));
        let (plain, saving, hint) = match (&paused, open) {
            (Some(_), true) if setup => (
                "Back to setup",
                "Save and return to setup",
                "Return to the open fight.",
            ),
            (Some(_), true) => (
                BACK_TO_FIGHT,
                "Save and return to fight",
                "Return to the open fight.",
            ),
            (Some(_), false) => (RESUME_FIGHT, "Save and resume", "Resume this fight."),
            (None, _) if run.is_some() && !self.run_holds() => (
                START_FIGHT,
                "Save and start",
                "Close the ended fight (History keeps it), save this encounter and start a fight.",
            ),
            (None, _) => (
                START_FIGHT,
                "Save and start",
                "Start a fight from this encounter.",
            ),
        };
        let fight = match paused {
            None => self.new_fight(editor),
            Some(run) => self.check_draft(editor, draft, false).and_then(|()| {
                if open {
                    return Ok(Fight::Return);
                }
                let target = run.target();
                self.resume_blocked(&target, false)
                    .map_or(Ok(Fight::Resume(target)), Err)
            }),
        };
        let follows = run.is_some_and(|run| run.source == draft.id);
        Some(Start {
            word: if draft.dirty(self.snapshot.as_ref()) { saving } else { plain },
            fight,
            reserve: saving,
            hint,
            another: paused.map(|_| self.new_fight(editor)),
            run_state: paused.as_ref().map(|run| run.state_words(!open)),
            help: paused.as_ref().map(|_| if follows {
                "Save updates this fight’s read-aloud text and notes. Roster changes apply to the next fight."
            } else {
                "Roster changes and notes apply to the next fight."
            }),
        })
    }

    /// Save the open encounter when it has changes, then start its fight or go back to it.
    pub fn start(&mut self, another: bool, active: &Campaign) {
        self.start_from(another, active, None, None);
    }

    pub(super) fn start_from(
        &mut self,
        another: bool,
        active: &Campaign,
        place: Option<PlanPlace>,
        approved: Option<Vec<NoteDeletion>>,
    ) {
        // A confirmation can leave the plan on screen for several frames.
        // Each attempt must retain the same way back if a write then fails.
        if let Some(line) = place.as_ref().filter(|line| line.has_line())
            && let Some(encounter) = self.open.id()
        {
            self.open.retry = Some(PlanRetry {
                session: line.session,
                encounter,
                key: line.key.clone(),
                copies: line.copies,
            });
        }
        if let Err(why) = self.begin(None, another, active, place, approved) {
            if self.creature_dirty() {
                self.pane = NarrowPane::Add;
                self.open.saved = Some(Err(why));
            } else if self.fault().is_none() {
                self.fail(why);
            }
        }
    }

    pub fn run_path(&mut self, path: &str, active: &Campaign) -> Result<(), String> {
        self.run_from(path, active, None)
    }

    pub(super) fn run_from(
        &mut self,
        path: &str,
        active: &Campaign,
        place: Option<PlanPlace>,
    ) -> Result<(), String> {
        let draft = Encounter::open(&active.path, path)?;
        if self.has_draft(draft.id) {
            self.visit(draft.id, open::Destination::Page, None)?;
            self.start_from(true, active, place, None);
            return Ok(());
        }
        self.begin(Some(draft.into()), true, active, place, None)
    }

    fn begin(
        &mut self,
        mut file: Option<Open>,
        another: bool,
        active: &Campaign,
        place: Option<PlanPlace>,
        approved: Option<Vec<NoteDeletion>>,
    ) -> Result<(), String> {
        self.read_now()?;
        let editor = file.as_ref().unwrap_or(&self.open);
        let start = self
            .start_of(editor, &self.saved_runs())
            .ok_or(STILL_READING)?;
        let ready = if another {
            start.another.unwrap_or(start.fight)
        } else {
            start.fight
        }?;
        // Recheck the exact save on disk before writing even the encounter.
        if let Fight::Resume(target) = &ready {
            self.checked_run(target, active)?;
        }
        if let Some(editor) = &mut file {
            let draft = editor.draft.as_mut().expect("an encounter");
            if draft.baseline.is_none() {
                draft.save(active, self.snapshot.as_ref().ok_or(STILL_READING)?)?;
                self.read_after_write();
            }
        } else if self.encounter_dirty() && !self.save_with(approved) || self.draft_dirty() {
            if let Some(pending) = &mut self.pending_save {
                pending.start = Some((another, place));
            }
            return Ok(());
        }
        match ready {
            Fight::Return => self.go_to_run = Some(RunEntry::Return),
            Fight::Resume(target) => self.open_paused(&target.path, active)?,
            Fight::New(roster) => {
                let editor = file.as_ref().unwrap_or(&self.open);
                let draft = editor.draft.as_ref().expect("an encounter");
                let run = self.start_run(active, draft, roster, place)?;
                if let Err(error) = self.close_ended_run(active) {
                    let fault = run.remove_untouched_setup(false);
                    return Err(fault.map_or_else(|| error.clone(), |f| format!("{error} {f}")));
                }
                self.install_run(run, RunEntry::Open);
            }
        }
        if file.is_some() {
            self.leave();
        } else if self.open.from_session.is_some() && self.go_to_run.is_some() {
            self.leave();
            if self.go_to_run == Some(RunEntry::Open) {
                self.go_to_run = Some(RunEntry::FromSession);
            }
        }
        Ok(())
    }

    fn start_run(
        &self,
        campaign: &Campaign,
        draft: &Encounter,
        roster: Participants,
        place: Option<PlanPlace>,
    ) -> Result<Run, String> {
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let text = disk::read(&campaign.path, &draft.path)?;
        if text != draft.baseline {
            return Err("The encounter changed on disk. Reload it before running.".into());
        }
        let entry = draft.entry()?;
        let Participants {
            folder,
            initiative,
            rows,
            automatic_hp,
        } = roster;
        let mut setup = draft.saved_form().clone();
        for row in &mut setup.rows {
            if let Some(reference) = &mut row.creature
                && (reference.id.is_some() || reference.key.is_some())
            {
                reference.link = None;
            }
        }
        let setup = splat::content::yaml::words(&Plan::setup(&setup).map_err(|e| e.to_string())?)?;
        let prose = list_formats::prose(entry);
        let mut run = Run::new(
            entry.id,
            draft.name.clone(),
            crate::encounter_run::keyed(&[], rows),
            format!(
                "{prose}\n\n{SETUP_HEADING}\n\nPhases, assumptions, completion conditions, and limits are resolved manually.\n\n```yaml\n{setup}\n```",
            ),
        )?;
        let options = &snapshot.options;
        run.set_plan(place);
        run.set_sides(Sides::from_encounter(&draft.more.sides));
        run.inspiration = options.rules.inspiration();
        run.configure_storage(campaign.id, &folder, initiative)?;
        if draft.more.combat_sync && campaign.dndbeyond_campaign_id.is_some() {
            run.keep_party_synced();
        }
        run.starting_hp(automatic_hp, &self.carry);
        Ok(run)
    }

    /// A fight that nobody planned: the party against one creature. The same one is used again
    /// while no fight of it is saved.
    pub fn start_fight_with(&mut self, fight: &crate::world::StartFight, active: &Campaign) {
        if let Err(error) = self.try_fight_with(fight, active) {
            self.fail(error);
        }
    }

    fn try_fight_with(
        &mut self,
        fight: &crate::world::StartFight,
        active: &Campaign,
    ) -> Result<(), String> {
        self.read_now()?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        if let Some(reason) = self.unplanned_blocked(fight) {
            return Err(reason);
        }
        let mut draft = Encounter::for_party(snapshot);
        if let Some(id) = fight.creature {
            let mut row = Row::slot(id, "enemies");
            row.count = RowCount::new(fight.count);
            if let Some(id) = fight.npc {
                row.set_npc(id, &fight.name);
            }
            draft.rows.push(row);
        }
        let runs = self.saved_runs();
        let same = |template: &Template| {
            let other = Encounter::open(&active.path, &template.path);
            !self.has_draft(template.id)
                && !runs.any_of(template.id)
                && other.is_ok_and(|other| same_fight(snapshot, &other, &draft))
        };
        let base = format!("Fight with {}", fight.name);
        let mut names = (1..).map(|n| match n {
            1 => base.clone(),
            n => format!("{base} {n}"),
        });
        let mut templates = HashMap::new();
        for template in snapshot.templates.iter() {
            templates
                .entry(template.name.to_lowercase())
                .or_insert(template);
        }
        let chosen = names.find_map(|name| match templates.get(&name.to_lowercase()).copied() {
            None => Some((name, None)),
            Some(template) if same(template) => Some((name, Some(template.path.clone()))),
            Some(_) => None,
        });
        let (name, existing) = chosen.unwrap_or_default();
        if let Some(path) = existing {
            self.run_path(&path, active)?;
        } else {
            draft.name = name;
            self.begin(Some(draft.into()), true, active, None, None)?;
        }
        if fight.creature.is_none()
            && let Some(run) = self.run.as_mut()
        {
            run.made_up(&fight.name);
            run.ad_hoc.npc = fight.npc;
        }
        Ok(())
    }

    // What other pages ask of the open draft.

    pub fn library_destination(&self) -> Option<(Uuid, String)> {
        if let Some(group) = self.open.draft.as_ref().and_then(|draft| draft.target()) {
            return Some((group.key, self.editor_group_label(group.id)?));
        }
        let (key, _) = self.open.title()?;
        Some((key, self.editor_label(&self.open)?))
    }

    /// Why the open encounter or group cannot take a creature of the Library.
    pub fn cannot_add_from_library(&self, id: Uuid) -> Option<String> {
        let creature = self.snapshot.as_ref()?.creature(id)?;
        self.cannot_add(self.adding()?, creature)
    }

    /// Add a creature that the Library just made. The result's id is for its Undo there.
    pub fn add_copy_to_draft(
        &mut self,
        id: Uuid,
        name: &str,
        count: u64,
    ) -> Option<design::ResultOrder> {
        self.add_new(self.adding()?, id, name, count);
        Some(self.open.row_acts.newest_first().next()?.id)
    }

    /// The encounters and the groups that have a creature of this package, saved or in an editor. One
    /// that shares its name with another has its folder.
    pub fn with_creatures_of(&self, package: Uuid) -> [Vec<String>; 2] {
        let Some(snapshot) = &self.snapshot else {
            return Default::default();
        };
        let catalogue = &snapshot.catalogue;
        let own = |id: Uuid| {
            let entry = catalogue.entries.get(&id);
            entry.is_some_and(|entry| entry.owner == package && entry.entry.kind == "creature")
        };
        let in_rows = |rows: &[Row]| rows.iter().filter_map(|row| row.id_in(catalogue)).any(own);
        // The name and the path of each one, and whether it loses a creature.
        let mut all: [BTreeMap<Uuid, (&str, &str, bool)>; 2] = Default::default();
        for row in snapshot.templates.iter() {
            let preview = snapshot.previews.get(&row.path);
            let mut roster = preview.into_iter().flat_map(|preview| &preview.roster);
            let loses = roster.any(|(_, member)| member.creature.is_some_and(own));
            all[0].insert(row.id, (&row.name, &row.path, loses));
        }
        let entries = catalogue.entries.values();
        let groups = entries.filter(|entry| entry.private && entry.entry.kind == "encounter_group");
        for group in groups.map(|group| &group.entry) {
            // The preview of a group leaves out the creatures that cannot join a fight.
            let setup = group.fields.get(Team::FIELD).cloned();
            let setup = setup.and_then(|setup| serde_yaml_ng::from_value::<GroupSetup>(setup).ok());
            let members = setup.into_iter().flat_map(|setup| setup.members);
            let rows: Vec<_> = members.map(|member| member.row()).collect();
            all[1].insert(group.id, (&group.name, &group.path, in_rows(&rows)));
        }
        for open in self.editors() {
            let draft = open.draft.iter();
            let encounter = draft
                .clone()
                .map(|draft| (0, draft.doc.id, &draft.name, &draft.path, &draft.rows));
            let groups = draft.flat_map(|draft| &draft.groups).chain(&open.group);
            let groups = groups.map(|group| (1, group.id, &group.name, &group.path, &group.rows));
            for (kind, id, name, path, rows) in encounter.chain(groups) {
                let known = all[kind].entry(id).or_insert((name, path, false));
                *known = (name, path, known.2 || in_rows(rows));
            }
        }
        all.map(|all| {
            let folder = |path| Path::new(path).parent().unwrap_or(Path::new(""));
            let named = all.values().map(|&(name, path, _)| (name, folder(path)));
            let labels = crate::campaigns::folder_labels(named).zip(all.values());
            let losing = labels.filter(|(_, (.., loses))| *loses);
            let mut labels: Vec<_> = losing.map(|(label, _)| label).collect();
            labels.sort();
            labels
        })
    }

    /// The unsaved words of the open encounter and of the groups, with the creatures they name, and
    /// of the open creature.
    pub fn draft_uses(&self) -> Vec<crate::world::texts::DraftUse> {
        fn words<M: Kind>(doc: &Doc<M>) -> crate::world::texts::DraftUse {
            let rows = doc.rows.iter().flat_map(|row| row.roster_ids(None));
            let words = [doc.name.clone(), doc.notes.to_string()]
                .into_iter()
                .chain(doc.loot.iter().cloned())
                .chain(rows.map(|id| id.to_string()));
            let words = words.collect::<Vec<_>>().join("\n");
            crate::world::texts::DraftUse::in_file(doc.path.clone(), words)
        }
        let own = self
            .editors()
            .flat_map(|open| &open.draft)
            .filter(|draft| draft.doc.dirty());
        let groups = self
            .editors()
            .flat_map(|open| {
                // Recovery keeps edits to saved groups until deletion is saved.
                let queued = open.draft.iter().flat_map(|draft| &draft.deleted);
                open.groups()
                    .chain(queued.filter(|group| group.baseline.is_some()))
            })
            .filter(|group| group.dirty());
        let creatures = self.editors().filter_map(|open| open.creature.as_ref());
        let creatures = creatures.filter(|form| form.dirty());
        let creatures = creatures.map(|form| {
            let words = format!("{}\n{}", form.fields.name, form.fields.body);
            crate::world::texts::DraftUse::in_file(form.path.clone(), words)
        });
        own.map(|draft| words(&draft.doc))
            .chain(groups.map(words))
            .chain(creatures)
            .collect()
    }
}

impl Snapshot {
    fn fighter(&self, row: &Row, initial: &Mapping) -> Result<Fighter, String> {
        let reference = row.creature.as_ref().ok_or("needs one creature.")?;
        let id = self.catalogue.resolve_ref(reference)?;
        let present = match row.extra.get("initial_presence").and_then(Value::as_str) {
            None | Some("active") => true,
            Some("absent" | "removed") => false,
            Some(_) => return Err("Splat cannot tell if it starts in the fight.".into()),
        };
        let overrides = Overrides::parse(&row.overrides)?;
        let mut fighter = Fighter::with_overrides(
            row.key.clone(),
            row.side.clone(),
            self.run_entry(id, overrides.name.as_deref(), row.npc_id()),
            initial,
            &overrides,
            present,
        )?;
        let group = row.extra.get("initiative_group").and_then(Value::as_str);
        fighter.initiative_group = group.map(str::to_owned);
        if let Some(role) = row.controller.get("role").and_then(Value::as_str) {
            fighter.npc = role != "player";
        }
        Ok(fighter)
    }
}

/// Whether two encounters set up the same fight, whatever the order of their rows.
fn same_fight(snapshot: &Snapshot, a: &Encounter, b: &Encounter) -> bool {
    let rows = |draft: &Encounter| {
        let mut rows: Vec<_> = draft
            .rows
            .iter()
            .map(|row| {
                let plain = Row {
                    key: String::new(),
                    creature: None,
                    ..row.clone()
                };
                (
                    row.id_in(&snapshot.catalogue),
                    splat::content::yaml::words(&plain).ok(),
                )
            })
            .collect();
        rows.sort();
        rows
    };
    a.more == b.more && rows(a) == rows(b)
}
