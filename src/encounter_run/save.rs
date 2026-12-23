//! The run's file, its steps, and Undo and Redo.
use super::*;
use splat_campaign::file_batch::{self, Print, Refusal};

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
    Changed,
    Gone,
    Failed(String),
}

impl Fault {
    fn words(&self) -> String {
        match self {
            Self::Changed => {
                "The run file changed on disk. Choose how to keep this run first.".into()
            }
            Self::Gone => {
                "The run file is gone. Save it again, or close the fight without it.".into()
            }
            Self::Failed(words) => words.clone(),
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

    fn write(&self, bytes: &[u8]) -> Result<(), Fault> {
        let failed = |words: String| {
            Fault::Failed(format!("{words} Fix the run folder outside Splat first."))
        };
        // Only the first write makes the folder: one that went stays the DM's to put back.
        if let (None, Some(folder)) = (&self.baseline, self.path.parent()) {
            fs::create_dir_all(folder)
                .map_err(|e| failed(splat_content::file_fault::on_make_folder(folder)(e)))?;
        }
        match file_batch::write(&self.path, self.bytes().map(|bytes| &**bytes), bytes) {
            Ok(()) => Ok(()),
            Err(Refusal::Changed) if matches!(self.path.try_exists(), Ok(false)) => {
                Err(Fault::Gone)
            }
            Err(Refusal::Changed | Refusal::Exists) => Err(Fault::Changed),
            Err(refusal) => Err(failed(refusal.words(&self.path))),
        }
    }
}

impl Run {
    pub(super) fn saved_form(&self, campaign: Uuid, state: &State) -> SavedRun {
        SavedRun {
            rest_order: self.rest_order,
            version: 1,
            recovery: self.recovery.clone(),
            campaign,
            id: self.id,
            name: self.name.clone(),
            source: self.source,
            initiative: self.initiative.clone(),
            inspiration: self.inspiration,
            state: state.clone(),
            setup_details: self.setup_details.clone(),
            keep_party_synced: self.keep_party_synced,
            spent_inspiration: self.spent_inspiration.clone(),
        }
    }

    pub(super) fn write_state(
        &mut self,
        state: &State,
        kept: Option<Arc<[u8]>>,
    ) -> Result<(), String> {
        let Some(storage) = &self.storage else {
            return Ok(());
        };
        let bytes = match kept {
            Some(bytes) => bytes,
            None => file_bytes(&self.saved_form(storage.campaign, state))?.into(),
        };
        if let Err(fault) = storage.write(&bytes) {
            let words = fault.words();
            let blocked = self.has_disk_conflict();
            match &fault {
                Fault::Changed if blocked => {}
                Fault::Gone | Fault::Failed(_) if blocked || !self.unsaved => {}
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

    pub fn has_disk_conflict(&self) -> bool {
        matches!(self.fault, Some(Fault::Changed))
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

    pub fn keep_this_run(&mut self) -> Result<(), String> {
        self.copy_failure = None;
        let storage = self.storage.as_mut();
        let storage = storage.ok_or("This run has no save location.")?;
        match fs::read(&storage.path) {
            Ok(bytes) => storage.holds(bytes.into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return self.save_as_new_run(),
            Err(e) => {
                let words = splat_content::file_fault::on_read(&storage.path)(e);
                self.copy_failure = Some(words.clone());
                return Err(words);
            }
        }
        (self.unsaved, self.fault, self.error) = (true, None, None);
        self.save()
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
        let copy_number = self.run_index.files().next_copy(folder, campaign, source);
        let mut recovery = self.recovery.clone();
        recovery.copied_from = Some(self.id);
        let gone = matches!(self.fault, Some(Fault::Gone));
        recovery.copy_number = match copy_number {
            Err(RunFolderFault::Missing(_)) if gone => recovery.copy_number + 1,
            number => number.map_err(|error| error.message())?,
        };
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
        copy.write(&bytes).map_err(|fault| fault.words())?;
        copy.holds(bytes);
        copy.logged = self.state.log.len();
        self.copied = copy.path.parent().map(|folder| {
            splat_campaign::changes::Seen::begin([(folder, splat_campaign::changes::ANY)])
        });
        self.changed();
        self.added.clear();
        (self.id, self.recovery, self.storage) = (id, recovery, Some(copy));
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
}

fn file_bytes(saved: &SavedRun) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())
}

impl Run {
    pub(super) fn file_now(&self) -> Option<Arc<[u8]>> {
        let file = self.storage.as_ref().filter(|_| !self.unsaved)?;
        file.bytes().cloned()
    }

    pub(super) fn push_step(&mut self, label: String, step: Step) {
        self.steps.retain(RunStep::on_branch);
        if self.steps.len() == UNDO_LIMIT {
            self.steps.remove(0);
        }
        let undo = format!("Undo: {label}");
        self.steps
            .push(RunStep::new(ResultOrder::step(), label, Some(undo), step));
        self.count_change();
    }

    fn count_change(&mut self) {
        self.added.clear();
        self.dm_steps += 1;
        self.count_step();
    }

    pub(super) fn count_step(&mut self) {
        self.revision.revise(|steps| {
            *steps += 1;
            crate::design::memo::Changed::Yes
        });
    }

    pub(super) fn last_applied(&self) -> Option<&RunStep> {
        self.steps.iter().rev().find(|step| step.applied())
    }

    pub fn strip_undo(&self) -> Option<ResultOrder> {
        let step = self.last_applied()?;
        (self.state.phase == Phase::Running && step.words == NEXT_STEP).then_some(step.id)
    }

    pub fn next_action(&self, redo: bool) -> Option<(ResultOrder, &str)> {
        // A fight's older deltas depend on its newest one. Other stores can still proceed.
        let (id, words, step) = RunStep::next(self.steps.iter(), redo, None)?;
        step.refused.is_none().then_some((id, words))
    }

    pub fn take_action(&mut self, id: ResultOrder) -> Option<String> {
        self.error = self.travel(id, true).err();
        self.error.clone()
    }

    pub fn undo(&mut self) {
        if let Some((id, _, _)) = RunStep::next(self.steps.iter(), false, None) {
            self.take_action(id);
        }
    }

    pub fn undo_button(&mut self) {
        if let Some(step) = self.last_applied() {
            self.error = self.travel(step.id, false).err();
        }
    }

    fn redo_step(&self) -> Option<(ResultOrder, &str)> {
        if let Some((id, label, _)) = RunStep::next(self.steps.iter(), true, None) {
            return Some((id, label));
        }
        // The Redo button can also reverse the most recent Undo button press.
        let (id, _, step) = RunStep::next(self.steps.iter(), false, None)?;
        (!step.applied()).then_some((id, &step.words))
    }

    pub fn redo(&mut self) {
        if let Some((id, _)) = self.redo_step() {
            self.take_action(id);
        }
    }

    pub(super) fn travel(&mut self, id: ResultOrder, key: bool) -> Result<(), String> {
        self.steps.retain(RunStep::live);
        let at = self
            .steps
            .iter()
            .position(|s| s.owns(id))
            .ok_or("That fight step is no longer available.")?;
        let mut step = self.steps.remove(at);
        let forward = !step.applied();
        let mut state = self.state.clone();
        step.travel(&mut state, forward);
        let file = self.file_now();
        let act = if forward { "redone" } else { "undone" };
        if let Err(why) = self.write_state(&state, step.file.clone()) {
            let why = format!("“{}” was not {act}. {why}", step.words);
            step.refused = Some(why.clone());
            self.steps.insert(at, step);
            return Err(why);
        }
        step.moved(key.then_some(id));
        step.file = file;
        self.unsaved = self.storage.is_none();
        // A number stays with its row: the row can go, and Setup can choose another one.
        if state.phase != Phase::Running || state.participants.len() < self.rows().len() {
            self.leave_amount();
        }
        let was = self.install(state);
        let started = was != Phase::Running && self.state.phase == Phase::Running;
        let turn = step.words == NEXT_STEP;
        self.notice = None;
        self.dock.offer = None;
        self.waiting = None;
        self.travel_numbers(&step, forward);
        self.count_change();
        if forward {
            if let Some(cast) = &step.cast {
                self.end_cast(cast.number);
            }
        } else {
            if started {
                self.page.show(Panel::Reference);
            }
            if let Some(cast) = step.cast.clone() {
                self.resume_cast(cast);
            }
        }
        if !forward && step.words == END_STEP {
            self.steps.retain(RunStep::applied);
        } else {
            self.steps.insert(at, step);
        }
        self.forget_removed_participants();
        let untouched = self.page.follows_turn
            && self.armed().is_none()
            && self.amount().is_empty()
            && self.keyboard_mark().is_none()
            && self.dock.shares.is_empty();
        if (turn && (forward || untouched)) || (forward && started) {
            self.follow_turn();
        }
        self.error = None;
        Ok(())
    }

    /// A typed total goes when its row gets another one.
    pub(super) fn install(&mut self, state: State) -> Phase {
        let old = std::mem::replace(&mut self.state, state);
        for (was, now) in old.participants.iter().zip(&self.state.participants) {
            let total = (now.key.clone(), Field::Total);
            let stays = |words: &String| crate::design::parse_signed(words) == now.initiative;
            if was.initiative != now.initiative && !self.typed.get(&total).is_some_and(stays) {
                self.typed.remove(&total);
            }
        }
        if let (Phase::Ended { outcome }, Phase::Running) = (&old.phase, &self.state.phase)
            && self.outcome.is_empty()
        {
            self.outcome.clone_from(outcome);
        }
        old.phase
    }

    pub(super) fn forget_removed_participants(&mut self) {
        let count = self.rows().len();
        let keys: BTreeSet<String> = self.rows().iter().map(|p| p.key.clone()).collect();
        self.page.effect_open.take_if(|key| !keys.contains(key));
        self.page
            .focus
            .take_if(|focus| matches!(focus, FocusTarget::Row(key, _) if !keys.contains(key)));
        self.syncs.retain(|index, _| *index < count);
        self.sync_shadows.retain(|index, _| *index < count);
        self.page.keep_fields(count);
        self.sheet_for = self.sheet_for.filter(|index| *index < count);
        self.forget_removed_rollers();
    }

    pub fn step_count(&self) -> usize {
        self.steps.iter().filter(|step| step.applied()).count()
    }

    pub fn last_step(&self) -> Option<&str> {
        self.last_applied().map(|step| step.words.as_str())
    }

    pub fn undo_label(&self) -> String {
        self.last_applied()
            .and_then(|step| step.undo.clone())
            .unwrap_or_else(|| "Undo".into())
    }

    pub fn redo_label(&self) -> Option<String> {
        self.redo_step().map(|(_, label)| format!("Redo: {label}"))
    }

    pub fn undo_continues(&self) -> bool {
        self.last_step() == Some(END_STEP)
    }
}
