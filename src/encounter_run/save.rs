//! The run's file, its steps, and Undo and Redo.
use super::*;
use splat_campaign::file_batch::{self, Print, Refusal, Written};

pub(super) struct Storage {
    pub path: PathBuf,
    pub hold: Option<splat_campaign::changes::Live>,
    pub root: PathBuf,
    pub campaign: Uuid,
    /// The bytes that Splat read or wrote last. Another file at this path is not replaced.
    pub baseline: Option<(Arc<[u8]>, Print)>,
    saved_lines: usize,
}

#[derive(Clone)]
pub(super) enum Fault {
    /// Another program changed the file, and the words for a file that could not go back.
    Changed(Option<String>),
    Failed(String),
}

impl Fault {
    fn words(&self) -> String {
        const CHANGED: &str = "The run file changed on disk.";
        const CHOOSE: &str = "Choose how to keep this run first.";
        match self {
            Self::Changed(None) => format!("{CHANGED} {CHOOSE}"),
            Self::Changed(Some(kept)) => format!("{CHANGED} {kept} {CHOOSE}"),
            Self::Failed(words) => words.clone(),
        }
    }
}

/// One step of the fight. In `steps` its state is the one before it, in `undone` the one after.
#[derive(Clone)]
pub(super) struct Step {
    pub state: State,
    pub label: String,
    pub from_sheet: bool,
    pub id: u64,
    pub arrival: Option<Arrival>,
    pub planned: bool,
    pub cast: Option<rolling::Cast>,
    /// The file with this state, while nothing else of the run changed.
    pub file: Option<Arc<[u8]>>,
}

impl Step {
    pub fn new(state: State, label: String) -> Self {
        Self {
            state,
            label,
            from_sheet: false,
            id: 0,
            arrival: None,
            planned: false,
            cast: None,
            file: None,
        }
    }
}

impl Storage {
    pub fn new(path: PathBuf, root: PathBuf, campaign: Uuid) -> Self {
        Self {
            path,
            hold: None,
            root,
            campaign,
            baseline: None,
            saved_lines: 0,
        }
    }

    pub fn holds(&mut self, bytes: Arc<[u8]>, lines: usize) {
        self.baseline = Some((bytes.clone(), Print::of(&bytes)));
        self.saved_lines = lines;
    }

    pub fn bytes(&self) -> Option<&Arc<[u8]>> {
        self.baseline.as_ref().map(|(bytes, _)| bytes)
    }

    fn write(&self, bytes: &[u8]) -> Result<(), Fault> {
        let failed = |words: String| {
            Fault::Failed(format!("{words} Fix the run folder outside Splat first."))
        };
        if !self.root.is_dir() {
            return Err(Fault::Failed(format!(
                "Campaign or run folder is gone: {}. Put the run folder back first.",
                self.root.display()
            )));
        }
        let folder = self.path.parent().unwrap_or(&self.root);
        fs::create_dir_all(folder)
            .map_err(|e| failed(splat_content::file_fault::on_make_folder(folder)(e)))?;
        match file_batch::write(&self.path, self.bytes().map(|bytes| &**bytes), bytes) {
            Written::Done(()) => Ok(()),
            Written::Refused(Refusal::Changed | Refusal::Exists) => Err(Fault::Changed(None)),
            Written::Refused(refusal) => Err(failed(refusal.words(&self.path))),
            Written::NotRestored { kept, error } => Err(Fault::Changed(Some(
                file_batch::not_restored_words(&self.path, &kept, &error),
            ))),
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

    /// Write `state` as the run's file, or put back the `kept` bytes that hold it. A refusal
    /// changes nothing but the save state.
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
                Fault::Changed(None) if blocked => {}
                Fault::Failed(_) if blocked || !self.unsaved => {}
                _ => self.fault = Some(fault),
            }
            return Err(words);
        }
        if let Some(storage) = &mut self.storage {
            storage.holds(bytes, state.log.len());
        }
        (self.unsaved, self.fault) = (false, None);
        (self.undo_refused, self.copy_failure) = (None, None);
        Ok(())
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

    pub fn has_disk_conflict(&self) -> bool {
        matches!(self.fault, Some(Fault::Changed(_)))
    }

    pub fn save_problem(&self) -> Option<String> {
        self.fault.as_ref().map(Fault::words)
    }

    /// A part of the run outside its steps changed, so no step can put back an old file.
    pub fn changed(&mut self) {
        self.unsaved = true;
        for step in self.steps.iter_mut().chain(&mut self.undone) {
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
        let mut folders = directory.ancestors();
        let root = folders.find(|path| path.is_dir());
        let root = root.ok_or("Campaign folder not found.")?.to_owned();
        let path = directory.join(format!("{}.json", self.id));
        self.storage = Some(Storage::new(path, root, campaign));
        (self.unsaved, self.fault) = (true, None);
        self.save()
    }

    /// Keep this fight over the file that changed: read that file now, then replace it.
    pub fn keep_this_run(&mut self) -> Result<(), String> {
        self.copy_failure = None;
        let lines = self.state.log.len();
        let storage = self.storage.as_mut();
        let storage = storage.ok_or("This run has no save location.")?;
        match fs::read(&storage.path) {
            Ok(bytes) => storage.holds(bytes.into(), lines),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => storage.baseline = None,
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
            let folder = self.path().and_then(Path::parent);
            let folder = folder.map_or_else(String::new, |at| format!(" in {}", at.display()));
            let why = format!(
                "Splat could not save a new file{folder}. {cause} Check the folder and try again."
            );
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
        recovery.copy_number = copy_number.map_err(|error| error.message())?;
        let mut copy = Storage::new(path, storage.root.clone(), storage.campaign);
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
        copy.holds(bytes, self.state.log.len());
        self.copied = copy.path.parent().map(|folder| {
            splat_campaign::changes::Seen::begin([(folder, &splat_campaign::changes::ANY)])
        });
        self.changed();
        self.added.clear();
        (self.id, self.recovery, self.storage) = (id, recovery, Some(copy));
        (self.unsaved, self.fault, self.error) = (false, None, None);
        (self.undo_refused, self.copy_failure) = (None, None);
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

    /// The changes that the file does not have.
    pub fn unsaved_summary(&self) -> Vec<String> {
        let saved = self.storage.as_ref().map_or(0, |file| file.saved_lines);
        let new = |step: &&Step| step.state.log.len() >= saved;
        let steps = self.steps.iter().filter(new);
        let changes: Vec<_> = steps
            .map(|step| change_words(&self.state, &step.label))
            .collect();
        if changes.is_empty() {
            vec!["Everything since the last save.".to_owned()]
        } else {
            changes
        }
    }
}

fn file_bytes(saved: &SavedRun) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())
}

pub(super) fn step_name(label: &str) -> &str {
    if label == END_STEP {
        "end fight"
    } else {
        label
    }
}

impl Run {
    /// The file that holds the state now, for the step that leaves it.
    pub(super) fn file_now(&self) -> Option<Arc<[u8]>> {
        let file = self.storage.as_ref().filter(|_| !self.unsaved)?;
        file.bytes().cloned()
    }

    /// The run is in its new state: keep the way back to the old one.
    pub(super) fn push_step(&mut self, mut step: Step) {
        if self.steps.len() == UNDO_LIMIT {
            self.steps.remove(0);
        }
        step.id = self.next_step;
        self.next_step += 1;
        self.undo_refused = None;
        self.added.clear();
        self.steps.push(step);
        self.dm_steps += 1;
        self.count_step();
    }

    pub(super) fn count_step(&mut self) {
        self.revision.revise(|steps| {
            *steps += 1;
            crate::design::memo::Changed::Yes
        });
    }

    pub fn undo(&mut self) {
        self.undo_refused = self.travel(false).err();
    }

    pub fn redo(&mut self) {
        self.undo_refused = self.travel(true).err();
    }

    /// Go one step back, or forward again. The file goes first, so a refusal changes nothing.
    pub(super) fn travel(&mut self, forward: bool) -> Result<(), String> {
        let from = if forward { &self.undone } else { &self.steps };
        let Some(step) = from.last().cloned() else {
            return Ok(());
        };
        let state = self.with_confirmations(&step.state);
        let file = self.file_now();
        self.write_state(&state, step.file).map_err(|why| {
            let label = step_name(&step.label);
            if forward {
                format!("Nothing was redone for {label}. {why}")
            } else if step.label == END_STEP {
                format!("The ending of {} was not undone. {why}", self.name)
            } else {
                format!("Nothing was undone for {label}. {why}")
            }
        })?;
        self.unsaved = self.storage.is_none();
        let state = std::mem::replace(&mut self.state, state);
        let started = state.phase != Phase::Running && self.state.phase == Phase::Running;
        let turn = step.label == NEXT_STEP;
        let there = Step {
            state,
            file,
            ..step
        };
        self.notice = None;
        self.dock.offer = None;
        if forward {
            self.undone.pop();
            let cast = there.cast.is_some();
            self.push_step(there);
            if cast {
                self.end_cast();
            }
        } else {
            self.steps.pop();
            self.dm_steps += 1;
            self.count_step();
            self.undo_refused = None;
            self.added.clear();
            let cast = there.cast.clone();
            // Undo of an ending or of an add to tonight's plan also changes other files.
            if there.label == END_STEP || there.planned {
                self.undone.clear();
            } else {
                self.undone.push(there);
            }
            if turn {
                self.interrupted = None;
            }
            if started {
                self.page.show(Panel::Reference);
            }
            if let Some(cast) = cast {
                self.resume_cast(cast);
            }
        }
        self.last_initiative = None;
        self.forget_removed_participants();
        let untouched = self.page.follows_turn
            && self.armed().is_none()
            && self.dock.amount.is_empty()
            && self.keyboard_mark().is_none()
            && self.page.halved.is_empty();
        if (turn && (forward || untouched)) || (forward && started) {
            self.follow_turn();
        }
        self.error = None;
        Ok(())
    }

    /// Every participant keeps what D&D Beyond confirmed since.
    pub(super) fn with_confirmations(&self, snapshot: &State) -> State {
        let mut state = snapshot.clone();
        for (p, now) in state.participants.iter_mut().zip(self.rows()) {
            p.combat_values = now.combat_values.clone();
        }
        state
    }

    pub(super) fn forget_removed_participants(&mut self) {
        let count = self.rows().len();
        let keys: BTreeSet<String> = self.rows().iter().map(|p| p.key.clone()).collect();
        self.page.effect_open.take_if(|key| !keys.contains(key));
        self.page
            .focus
            .take_if(|focus| matches!(focus, FocusTarget::Row(key, _) if !keys.contains(key)));
        self.totals.retain(|key, _| keys.contains(key));
        self.syncs.retain(|index, _| *index < count);
        self.sync_shadows.retain(|index, _| *index < count);
        self.setup_inputs.retain(|index, _| *index < count);
        self.page.keep_fields(count);
        self.sheet_for = self.sheet_for.filter(|index| *index < count);
        self.forget_removed_rollers();
    }

    pub fn undo_refused(&self) -> Option<&str> {
        self.undo_refused.as_deref()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    pub fn last_step(&self) -> Option<&str> {
        self.steps.last().map(|step| step.label.as_str())
    }

    pub fn undo_label(&self) -> String {
        match self.last_step() {
            Some(label) => format!("Undo: {}", step_name(label)),
            None => "Undo".to_owned(),
        }
    }

    pub fn redo_label(&self) -> Option<String> {
        let step = self.undone.last()?;
        Some(format!("Redo: {}", step_name(&step.label)))
    }

    pub fn undo_continues(&self) -> bool {
        self.last_step() == Some(END_STEP)
    }

    pub fn empty_undo_reason(&self) -> &str {
        match &self.undo_boundary {
            Some(words) => words,
            None if self.reopened => UNDO_NOT_KEPT,
            None => "Nothing to undo",
        }
    }
}
