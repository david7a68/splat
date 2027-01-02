//! The run's file, its steps, and Undo and Redo.
use super::notes::ChangedFile;
use super::*;
use splat_campaign::file_batch::{self, Print, Refusal};
use splat_campaign::history::or_stop;

pub(super) struct Storage {
    pub path: PathBuf,
    pub hold: Option<splat_campaign::changes::Live>,
    pub campaign: Uuid,
    pub baseline: Option<(Arc<[u8]>, Print)>,
    /// The lines of the Log that are in the file.
    pub logged: usize,
}

#[derive(Clone)]
pub(super) enum Fault {
    Changed { file: ChangedFile, again: bool },
    Gone,
    Failed(String),
}

impl Fault {
    fn words(&self) -> String {
        match self {
            Self::Changed { file, again } => {
                let name = &file.name;
                if *again {
                    format!("{name} changed again. No file was replaced.")
                } else {
                    format!("{name} changed on disk. Choose how to keep this fight.")
                }
            }
            Self::Failed(words) => words.clone(),
            Self::Gone => {
                "The run file is gone. Save it again, or close the fight without it.".into()
            }
        }
    }
}

impl Storage {
    pub fn new(path: PathBuf, campaign: Uuid) -> Self {
        Self {
            path,
            hold: None,
            campaign,
            baseline: None,
            logged: 0,
        }
    }

    pub fn holds(&mut self, bytes: Arc<[u8]>) {
        let print = Print::of(&bytes);
        self.baseline = Some((bytes, print));
    }

    pub fn bytes(&self) -> Option<&Arc<[u8]>> {
        self.baseline.as_ref().map(|(bytes, _)| bytes)
    }

    pub fn seen(&self) -> Option<&Print> {
        self.baseline.as_ref().map(|(_, seen)| seen)
    }

    fn write(&self, bytes: &[u8], confirmed: Option<&Print>) -> Result<(), Fault> {
        // Only the first write makes the folder: one that went stays the DM's to put back.
        let written = match (confirmed, self.seen()) {
            (Some(shown), _) => file_batch::overwrite_seen(&self.path, shown, bytes),
            (None, Some(seen)) => file_batch::replace_seen(&self.path, seen, bytes),
            (None, None) => file_batch::write(&self.path, None, bytes),
        };
        match written {
            Ok(()) => Ok(()),
            Err(Refusal::Changed | Refusal::Exists) => Err(self.conflict(confirmed.is_some())),
            Err(refusal) => Err(Fault::Failed(refusal.words(&self.path))),
        }
    }

    /// Record the outside version for the next decision. It is never a baseline for Save or Undo.
    fn conflict(&self, again: bool) -> Fault {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Fault::Gone,
            Err(e) => return Fault::Failed(splat_content::file_fault::on_read(&self.path)(e)),
        };
        let file = ChangedFile {
            name: splat_content::file_fault::shown(&self.path),
            seen: Print::of(&bytes),
        };
        Fault::Changed { file, again }
    }
}

impl Run {
    pub(super) fn saved_form(&self, campaign: Uuid, state: &State) -> SavedRun {
        SavedRun {
            party: self.marks().map(|(row, mark)| (row, *mark)).collect(),
            version: 1,
            recovery: self.recovery.clone(),
            campaign,
            id: self.id,
            name: self.name.clone(),
            source: self.source,
            plan: self.plan.at(&state.phase),
            initiative: self.initiative.clone(),
            inspiration: self.inspiration,
            state: state.clone(),
            setup_details: self.setup_details.clone(),
            keep_party_synced: self.keep_party_synced,
            spent_inspiration: self.spent_inspiration.clone(),
            read_only_sheets: self.read_only_sheets.clone(),
        }
    }

    pub(super) fn write_state(
        &mut self,
        state: &State,
        kept: Option<Arc<[u8]>>,
    ) -> Result<(), String> {
        self.write_checked(state, kept, None)
    }

    fn write_checked(
        &mut self,
        state: &State,
        kept: Option<Arc<[u8]>>,
        confirmed: Option<Print>,
    ) -> Result<(), String> {
        let Some(storage) = &self.storage else {
            return Ok(());
        };
        let bytes = match kept {
            Some(bytes) => bytes,
            None => file_bytes(&self.saved_form(storage.campaign, state))?.into(),
        };
        if let Err(fault) = storage.write(&bytes, confirmed.as_ref()) {
            if matches!(fault, Fault::Changed { .. }) {
                self.dock.chosen.clear();
                // A retry of Undo must refer to the outstanding decision.
                if confirmed.is_none()
                    && let Some(shown @ Fault::Changed { .. }) = &self.fault
                {
                    return Err(shown.words());
                }
            }
            let words = fault.words();
            match (&fault, confirmed) {
                // A failed write leaves the choice open. Never retry a replacement on autosave.
                (Fault::Failed(_), Some(_)) => {
                    self.copy_failure = Some(format!(
                        "{words} Fix the run folder before replacing the file."
                    ));
                }
                (_, Some(_)) => (self.error, self.fault) = (None, Some(fault)),
                (Fault::Gone | Fault::Failed(_), None)
                    if self.has_disk_conflict() || !self.unsaved => {}
                _ => self.fault = Some(fault),
            }
            return Err(words);
        }
        if let Some(storage) = &mut self.storage {
            storage.holds(bytes);
            storage.logged = state.log.len();
        }
        if self.fault.take().is_some() {
            self.error = None;
        }
        self.saved();
        Ok(())
    }

    fn saved(&mut self) {
        (self.unsaved, self.copy_failure) = (false, None);
        // A file refusal blocks the key only until the fight can write again.
        for step in &mut self.steps {
            step.refused = None;
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        if self.storage.is_none() {
            return Err("This run has no save location.".into());
        }
        if !self.unsaved {
            return Ok(());
        }
        let state = self.state.clone();
        self.write_state(&state, None)
    }

    pub fn autosave(&mut self) {
        if self.unsaved && self.storage.is_some() && !self.has_disk_conflict() {
            let _ = self.save();
        }
    }

    pub fn needs_save(&self) -> bool {
        self.unsaved
    }

    /// What the file does not hold, with the newest acts, for a question that can lose them.
    pub fn unsaved_acts(&self) -> String {
        let logged = self.storage.as_ref().map_or(0, |file| file.logged);
        let lost = self
            .steps
            .iter()
            .filter(|step| step.applied() && step.log.0 >= logged);
        let lost: Vec<_> = lost.rev().map(|step| step.words.as_str()).collect();
        let more = lost.len().saturating_sub(3);
        let more = (more > 0).then(|| format!("{more} more"));
        let named = lost.iter().take(3).map(|label| (*label).to_owned());
        let named: Vec<_> = named.chain(more).collect();
        let since = "everything since the last save";
        match named.is_empty() {
            true => since.to_owned(),
            false => format!("{since}: {}", named.join("; ")),
        }
    }

    pub(super) fn changed_file(&self) -> Option<&ChangedFile> {
        match &self.fault {
            Some(Fault::Changed { file, .. }) => Some(file),
            _ => None,
        }
    }

    pub fn has_disk_conflict(&self) -> bool {
        self.changed_file().is_some()
    }

    /// The words for `Fix::SaveAsNew`: a new file has a new identity, also when the old one is
    /// gone, which can come back under another name.
    pub fn save_fix(&self) -> &'static str {
        match self.fault {
            Some(Fault::Gone) => "Save it again",
            _ => "Save as a new file",
        }
    }

    pub fn save_problem(&self) -> Option<String> {
        self.fault.as_ref().map(Fault::words)
    }

    pub fn changed(&mut self) {
        self.unsaved = true;
        for step in &mut self.steps {
            step.file = None;
        }
    }

    pub fn configure_storage(
        &mut self,
        campaign: Uuid,
        directory: &Path,
        initiative: Initiative,
    ) -> Result<(), String> {
        self.initiative = initiative;
        let path = directory.join(format!("{}.json", self.id));
        self.storage = Some(Storage::new(path, campaign));
        (self.unsaved, self.fault) = (true, None);
        self.save()
    }

    pub(crate) fn keep_this_run(&mut self) -> Result<(), String> {
        let seen = self
            .changed_file()
            .ok_or("The fight has no file conflict.")?
            .seen;
        self.copy_failure = None;
        // A refused Undo can leave no unsaved step. The DM has now asked to save this fight.
        self.unsaved = true;
        self.write_checked(&self.state.clone(), None, Some(seen))
    }

    pub fn save_as_new_run(&mut self) -> Result<(), String> {
        self.write_copy().map_err(|cause| {
            let why = format!("Splat could not save a new file. {cause} Try again.");
            self.copy_failure = Some(why.clone());
            why
        })
    }

    fn write_copy(&mut self) -> Result<(), String> {
        let storage = self.storage.as_ref();
        let storage = storage.ok_or("This run has no save location.")?;
        let folder = storage.path.parent().ok_or("Invalid run location")?;
        let id = crate::hermetic::new_uuid();
        let now = crate::hermetic::now();
        let time = calendar_time(now).replace([' ', ':'], "-");
        let path = folder.join(format!("{time}-{:02}-UTC-{id}.json", now % 60));
        let (campaign, source) = (storage.campaign, self.source);
        let mut recovery = self.recovery.clone();
        recovery.copied_from = Some(self.id);
        recovery.copy_number = self
            .run_index
            .files()
            .next_copy(folder, campaign, source)
            .map_err(|error| error.open_fight_message())?;
        let mut copy = Storage::new(path, storage.campaign);
        if storage.hold.is_some() {
            copy.hold = Some(splat_campaign::changes::Live::hold(copy.path.clone(), None));
        }
        let bytes: Arc<[u8]> = file_bytes(&SavedRun {
            id,
            recovery: recovery.clone(),
            ..self.saved_form(copy.campaign, &self.state)
        })?
        .into();
        // A recovery copy needs the original folder even if the file itself went away.
        file_batch::create(&copy.path, &bytes)
            .map_err(splat_content::file_fault::on_write(&copy.path))?;
        let _ = file_batch::sync_folder(folder);
        copy.holds(bytes);
        copy.logged = self.state.log.len();
        self.copied = copy.path.parent().map(|folder| {
            splat_campaign::changes::Seen::begin([(folder, splat_campaign::changes::ANY)])
        });
        self.changed();
        self.added.clear();
        (self.id, self.recovery, self.storage) = (id, recovery, Some(copy));
        self.continue_refusal = None;
        self.listed_copies = None;
        (self.fault, self.error) = (None, None);
        self.saved();
        Ok(())
    }

    pub fn hold_file(&mut self, _: crate::encounters::InWindow) {
        if let Some(storage) = self.storage.as_mut().filter(|file| file.hold.is_none()) {
            let bytes = storage.bytes().map(|bytes| &**bytes);
            let hold = splat_campaign::changes::Live::hold(storage.path.clone(), bytes);
            storage.hold = Some(hold);
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.storage.as_ref().map(|storage| storage.path.as_path())
    }

    pub(crate) fn path_in(&self, campaign: Uuid) -> Option<&Path> {
        let storage = self.storage.as_ref()?;
        (storage.campaign == campaign).then_some(&storage.path)
    }
}

fn file_bytes(saved: &SavedRun) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())
}

impl Run {
    pub(super) fn file_now(&self) -> Option<Arc<[u8]>> {
        let file = self.storage.as_ref().filter(|_| !self.unsaved)?;
        file.bytes().cloned()
    }

    pub(super) fn push_step(&mut self, label: command::StepWords, mut step: Step) {
        self.steps.retain(RunStep::applied);
        if self.steps.len() == UNDO_LIMIT {
            self.committed.keep(&mut self.steps.remove(0));
        }
        let undo = Some(format!("Undo: {}", label.whole));
        step.short = label.short;
        step.chosen = std::mem::take(&mut self.dock.chosen);
        let id = ResultOrder::step(HasUndo::Now);
        self.steps.push(RunStep::new(id, label.whole, undo, step));
        self.count_change(RunAct::Done(id.number()));
    }

    fn count_change(&mut self, act: RunAct) {
        self.added.clear();
        self.last_act = act;
        self.count_step();
    }

    pub(super) fn count_step(&mut self) {
        self.recheck_effect_refusal();
        self.revision.revise(|steps| {
            *steps += 1;
            crate::design::memo::Changed::Yes
        });
    }

    pub(super) fn next_step(&self, redo: bool) -> Option<&RunStep> {
        RunStep::next(self.steps.iter(), redo)
    }

    /// What Undo takes back next, with its label and the short words of it: the newest choice for
    /// the armed action, else the newest step of the fight.
    fn newest(&self) -> Option<(ResultOrder, Option<&str>, &[String; 2])> {
        let choice = self.last_choice();
        let choice = choice.map(|choice| (choice.id, choice.undo.as_deref(), &choice.short));
        choice.or_else(|| {
            let step = self.next_step(false)?;
            Some((step.id, step.undo.as_deref(), &step.short))
        })
    }

    pub fn strip_undo(&self) -> Option<ResultOrder> {
        if self.last_choice().is_some() {
            return None;
        }
        let step = self.next_step(false)?;
        (self.state.phase == Phase::Running && step.words == NEXT_STEP).then_some(step.id)
    }

    /// False after an Undo of this step, until Redo.
    #[cfg(feature = "test-support")]
    pub fn step_applied(&self, id: ResultOrder) -> Option<bool> {
        if self.dock.chosen.iter().any(|choice| choice.id == id) {
            return Some(true);
        }
        let step = self.steps.iter().find(|step| step.id == id);
        step.map(RunStep::applied)
    }

    pub fn next_action(&self, redo: bool) -> Option<crate::design::acts::Choice> {
        if let Some(choice) = self.last_choice().filter(|_| !redo) {
            return Some(choice.choice(""));
        }
        // Older fight deltas depend on this one. Its button can retry a refused write.
        self.next_step(redo)
            .filter(|s| s.refused.is_none())
            .map(|s| s.choice(""))
    }

    /// A refused write leaves the step on its button, outside the key order.
    pub fn retry_label(&self, redo: bool) -> Option<String> {
        self.next_step(redo)?.refused.as_ref()?;
        if redo {
            self.redo_label()
        } else {
            Some(self.undo_label())
        }
    }

    pub fn redo_id(&self) -> Option<ResultOrder> {
        self.next_step(true).map(|step| step.id)
    }

    /// Only a forward step from the results back into play is a Redo of Continue.
    pub fn continue_redo(&self) -> Option<ResultOrder> {
        if !self.ended() {
            return None;
        }
        let step = self.next_step(true)?;
        (step.rest[1].phase == Phase::Running).then_some(step.id)
    }

    pub(crate) fn take_action(&mut self, id: ResultOrder) -> Option<String> {
        self.error = if self.take_choice_back(id) {
            None
        } else {
            self.travel(id).err()
        };
        if self.state.phase == Phase::Running {
            // The row of Amount can change with the step.
            self.page.end_act(false);
        }
        self.error.clone()
    }

    pub fn undo(&mut self) {
        if let Some(id) = self.newest().map(|(id, ..)| id) {
            self.take_action(id);
        }
    }

    #[cfg(test)]
    pub(super) fn redo(&mut self) {
        if let Some(id) = self.redo_id() {
            self.take_action(id);
        }
    }

    pub(super) fn travel(&mut self, id: ResultOrder) -> Result<(), String> {
        let at = self
            .steps
            .iter()
            .position(|s| s.id == id)
            .ok_or("That fight step is no longer available.")?;
        let mut step = self.steps.remove(at);
        let forward = !step.applied();
        let mut state = self.state.clone();
        step.travel(&mut state, forward);
        if step.turned() {
            self.committed.restore_turn(&mut state);
        }
        let file = self.file_now();
        let act = if forward { "redone" } else { "undone" };
        let waits = self.still_waits(&state);
        let written = match waits.clone() {
            Some(why) => Err(why),
            None => {
                // Travel keeps the current outcomes, but a cached file can predate an ending.
                let target = &step.rest[usize::from(forward)];
                let kept = step.file.clone().filter(|_| {
                    target.past_outcomes == state.past_outcomes
                        && target.turn_counters == state.turn_counters
                });
                or_stop(|| self.write_state(&state, kept))
            }
        };
        if let Err(why) = written {
            let why = format!("“{}” was not {act}. {why}", step.words);
            // Only a file refusal blocks the key. The DM ends the other one, then presses again.
            step.refused = waits.is_none().then(|| why.clone());
            self.steps.insert(at, step);
            crate::design::acts::tried(id, forward, true);
            return Err(why);
        }
        crate::design::acts::tried(id, forward, false);
        step.moved();
        step.file = file;
        self.unsaved = self.storage.is_none();
        // A number stays with its row: the row can go, and Setup can choose another one.
        if state.phase != Phase::Running || state.participants.len() < self.rows().len() {
            // The number of an armed action goes or stays with its targets.
            if self.own_number().is_some() {
                self.returned = None;
            }
            self.leave_amount();
        }
        let keyboard = self.keyboard_in(&state);
        let undo_end = !forward && step.words == END_STEP;
        let was = self.install(state, undo_end);
        let started = was != Phase::Running && self.state.phase == Phase::Running;
        (self.notice, self.kept_temp) = (None, None);
        self.end_waiting();
        self.travel_numbers(&step, forward);
        self.travel_arrival(&mut step.arrival, forward);
        let chosen = std::mem::take(&mut self.dock.chosen);
        let act = if forward {
            RunAct::Done
        } else {
            RunAct::Undone
        };
        self.count_change(act(id.number()));
        if forward {
            if let Some(cast) = step.cast.clone() {
                self.resume_cast(cast);
                self.end_cast(!step.numbers.all().is_empty());
            }
        } else {
            if started {
                self.page.show(Panel::Reference);
            }
            if let Some(cast) = step.cast.clone() {
                self.resume_cast(cast);
                if let Some(id) = self.own_number().map(|number| number.id)
                    && self.amount().is_empty()
                {
                    self.take_back(id);
                }
            }
            if matches!(step.numbers, dock::Applied::Field { .. }) {
                self.returned = self.field_now();
            }
        }
        if let Some(cast) = &step.cast {
            // The step keeps the choices for its own action. The present ones are for another one.
            let waits = self.armed().filter(|_| !forward).map(|armed| armed.id);
            if let Some(id) = waits {
                let own = cast.is_of(id);
                self.dock.chosen = if own { step.chosen.clone() } else { chosen };
            }
        } else {
            // The choices from before the step are the older ones.
            step.chosen.extend(chosen);
            if !forward && self.armed().is_some() {
                self.dock.chosen = std::mem::take(&mut step.chosen);
            }
        }
        let starts_turn = step.starts_turn && self.state.phase == Phase::Running;
        if undo_end {
            self.steps.retain(RunStep::applied);
        } else {
            self.steps.insert(at, step);
        }
        let untouched = self.page.follows_turn
            && self.armed().is_none()
            && self.amount().is_empty()
            && self.keyboard_mark().is_none()
            && self.dock.shares.is_empty();
        let follows = starts_turn && (forward || (untouched && !started));
        self.follow_step(follows, keyboard);
        self.error = None;
        Ok(())
    }

    /// A typed total goes when its row gets another one.
    pub(super) fn install(&mut self, state: State, keep_outcome: bool) -> Phase {
        self.continue_refusal = None;
        self.reviewed_save = None;
        // Both commands and Undo start with the current state. Only End adds to the set.
        debug_assert!(self.state.past_outcomes.is_subset(&state.past_outcomes));
        let old = std::mem::replace(&mut self.state, state);
        for (was, now) in old.participants.iter().zip(&self.state.participants) {
            let total = (now.key.clone(), Field::Total);
            let stays = |words: &String| crate::design::parse_signed(words) == now.initiative;
            if was.initiative != now.initiative && !self.typed.get(&total).is_some_and(stays) {
                self.typed.remove(&total);
            }
        }
        if self.state.phase == Phase::Running {
            self.outcome.resume(&old.phase, keep_outcome);
        } else {
            // Only a fight that runs has several targets.
            self.page.set_other_targets(BTreeSet::new());
        }
        self.page.most_rows = match old.phase {
            Phase::Setup => 0,
            _ => self.page.most_rows.max(old.order.len()),
        };
        old.phase
    }

    /// Why a row cannot leave the fight in `next`: something of it would be lost.
    pub(super) fn still_waits(&self, next: &State) -> Option<String> {
        let mut leave = self.state.order.iter().filter(|row| !next.has(**row));
        leave.find_map(|row| self.row_waits(*row, *row >= next.participants.len()))
    }

    /// What of this row would be lost without it. An `arrival` that Undo takes away goes with its
    /// numbers and its open rest, but not with words, or with a change that the sheet did not get.
    fn row_waits(&self, row: usize, arrival: bool) -> Option<String> {
        let p = &self.rows()[row];
        let mut numbers = self.waits_for(Some(&p.key));
        let open = self.shares_to_leave();
        numbers.extend(open.iter().filter(|it| it.row.as_ref() == Some(&p.key)));
        // Setup shows no number. One that is left from the fight goes and comes with its creature.
        if arrival || self.state.phase == Phase::Setup {
            numbers.clear();
        }
        let typed = |field| {
            self.typed(&p.key, field)
                .is_some_and(|it| !it.trim().is_empty())
        };
        let sync = self.syncs.get(&row);
        let what = if let Some(number) = numbers.first() {
            let verb = match number.waiting_for() {
                dock::Wait::Correction => "Correct",
                _ => "Apply",
            };
            format!("{verb} or clear {}", dock::amount_words(&number.words))
        } else if typed(Field::Note) {
            "Save or clear the note".into()
        } else if typed(Field::Effect) {
            "Add or clear the effect".into()
        } else if !arrival && sync.is_some_and(|sync| sync.preparing_rest()) {
            "Take or cancel the rest".into()
        } else if self.sheet_waits(row) {
            "Send or settle the D&D Beyond changes".into()
        } else {
            return None;
        };
        Some(format!("{what} for {} first.", p.shown_name()))
    }

    /// The page goes to the creature whose turn starts. When a row left (`keyboard` is where the
    /// keyboard goes), what the DM chose stays, also when the turn left with that row.
    pub(super) fn follow_step(&mut self, starts_turn: bool, keyboard: Option<usize>) {
        match keyboard {
            Some(keyboard) => self.forget_removed_participants(keyboard),
            None if starts_turn => self.follow_turn(),
            None => {}
        }
    }

    fn forget_removed_participants(&mut self, keyboard: usize) {
        let here: BTreeSet<usize> = self.state.order.iter().copied().collect();
        let keys: BTreeSet<String> = self.state.here().map(|(_, p)| p.key.clone()).collect();
        self.page.effect_open.take_if(|key| !keys.contains(key));
        self.page
            .focus
            .take_if(|focus| matches!(focus, FocusTarget::Row(key, _) if !keys.contains(key)));
        self.syncs.retain(|row, _| here.contains(row));
        self.sync_shadows.retain(|row, _| here.contains(row));
        self.page.live_initiative.take_if(|row| !here.contains(row));
        self.sheet_for.take_if(|row| !here.contains(row));
        self.sheet_inspiration.retain(|row, _| here.contains(row));
        self.drop_targets_that_left(&here);
        if !here.contains(&self.page.selected) {
            match self.current() {
                Some(current) => self.page.follow_turn(current),
                None => self.page.select_row(keyboard),
            }
        }
        self.set_key_row(keyboard);
    }

    pub fn step_count(&self) -> usize {
        self.steps.iter().filter(|step| step.applied()).count()
    }

    pub fn has_undo(&self) -> bool {
        self.newest().is_some()
    }

    pub fn last_step(&self) -> Option<&str> {
        self.next_step(false).map(|step| step.words.as_str())
    }

    pub fn undo_label(&self) -> String {
        let undo = self.newest().and_then(|(_, undo, _)| undo);
        undo.unwrap_or("Undo").to_owned()
    }

    /// The act and the creature of [`Self::undo_label`], for a place with little room.
    pub fn undo_short(&self) -> [&str; 2] {
        let short = self.newest().map(|(_, _, short)| short);
        short.map_or([""; 2], |short| short.each_ref().map(String::as_str))
    }

    pub fn redo_label(&self) -> Option<String> {
        self.next_step(true)
            .map(|step| format!("Redo: {}", step.words))
    }

    pub fn undo_continues(&self) -> bool {
        self.last_step() == Some(END_STEP)
    }
}
