//! Settings for recording and processing: which input, which speech service, which LLM.
//! The choices live in a small file beside the settings file. Keys live in the keyring.
use super::{
    ANTHROPIC_MODEL, ANTHROPIC_URL, CODEX_MODEL, Config, OPENAI_SPEECH_MODEL, OPENAI_URL, Provider,
};
use crate::state_context::StateContext;
use crate::{
    credentials::{self, KeySlot},
    design::outcome::{Fault, FaultMessage, Messages, Notice, Sentence, Severity},
    recording::{self, Probe},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
};
use zeroize::{Zeroize, Zeroizing};

/// A fault of the recording settings, the recorder or a key, by kind. The kind decides its
/// severity, so each one has one tone wherever it shows.
enum SettingsFault<'a> {
    /// The settings file cannot be read: Splat keeps it, and Save waits for the DM.
    Unreadable(&'a str),
    /// The settings file Splat read or wrote is gone: its name.
    Gone(&'a str),
    /// Fields the DM and an outside edit both changed: each with the file's words.
    Conflict(&'a str),
    /// A change was not saved: the system's words.
    NotSaved(&'a str),
    /// No recorder is installed on this computer.
    NoRecorder,
    /// The keyring did not keep or remove a key: its words. Splat holds the key until it closes.
    KeyNotKept(&'a str),
    /// The saved key is for another service, so Splat does not send it.
    KeyForAnother { owner: &'a str, target: &'a str },
}

impl Fault for SettingsFault<'_> {
    fn severity(&self) -> Severity {
        match self {
            Self::Unreadable(_) | Self::Gone(_) => Severity::CannotRead,
            Self::Conflict(_) => Severity::NeedsFixing,
            Self::NotSaved(_) | Self::KeyNotKept(_) => Severity::NotSaved,
            Self::NoRecorder | Self::KeyForAnother { .. } => Severity::NeedsFixing,
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "the faults carry the settings reader’s, the system’s and the keyring’s words"
    )]
    fn cause(&self) -> Sentence {
        use crate::sentence;
        match self {
            Self::Unreadable(words) => Sentence::outside(*words)
                .unwrap_or(sentence!("The settings file could not be read."))
                .then(sentence!(
                    "Splat keeps it, and Save waits. Fix it and read it again, or replace it with these settings."
                )),
            Self::Gone(name) => sentence!(
                "{} is gone. Save waits until you make it again with these settings.",
                *name
            ),
            Self::Conflict(words) => sentence!(
                "The settings file changed outside Splat where you changed it too. {}. Choose whose words stay.",
                *words
            ),
            Self::NotSaved(error) => {
                let said = sentence!("These settings were not saved.");
                match Sentence::outside(*error) {
                    Some(error) => said.then(error),
                    None => said,
                }
            }
            Self::NoRecorder => sentence!(
                "No recorder found. Install pw-record (PipeWire), parecord (PulseAudio) or arecord (ALSA). Notes and the timeline work without one."
            ),
            Self::KeyNotKept(error) => Sentence::outside(*error)
                .unwrap_or(sentence!("The key was not saved on this computer."))
                .then(sentence!("Splat keeps the key until it closes.")),
            Self::KeyForAnother { owner, target } => sentence!(
                "The saved key is for {}, so Splat will not send it to {}.",
                owner,
                target
            ),
        }
    }
}

/// Common services, to fill the address. The DM can still enter any other.
type Preset = (&'static str, Provider, &'static str, &'static str);
const OPENAI_COMPATIBLE: Provider = Provider::OpenAiCompatible;

const LLM_CHOICES: [Preset; 6] = [
    (
        "Codex CLI, GPT-6.1 Sol",
        Provider::CodexCli,
        "",
        CODEX_MODEL,
    ),
    (
        "Anthropic",
        Provider::Anthropic,
        ANTHROPIC_URL,
        ANTHROPIC_MODEL,
    ),
    ("OpenAI", OPENAI_COMPATIBLE, OPENAI_URL, ""),
    (
        "Google Gemini",
        OPENAI_COMPATIBLE,
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "",
    ),
    (
        "OpenRouter",
        OPENAI_COMPATIBLE,
        "https://openrouter.ai/api/v1",
        "",
    ),
    (
        "Ollama on this computer",
        OPENAI_COMPATIBLE,
        "http://localhost:11434/v1",
        "",
    ),
];
const SPEECH_CHOICES: [Preset; 3] = [
    ("OpenAI", OPENAI_COMPATIBLE, OPENAI_URL, OPENAI_SPEECH_MODEL),
    (
        "Groq",
        OPENAI_COMPATIBLE,
        "https://api.groq.com/openai/v1",
        "",
    ),
    (
        "whisper.cpp on this computer",
        OPENAI_COMPATIBLE,
        "http://localhost:8080/v1",
        "",
    ),
];
const OTHER_SERVICE: &str = "Another service";

#[cfg_attr(any(test, feature = "test-support"), derive(Default))]
struct Store {
    path: Option<PathBuf>,
    /// The file's bytes as Splat last read or wrote them (`None`: no file). A save replaces the
    /// file only while it still holds them.
    baseline: Option<Vec<u8>>,
}

/// What a read of the settings file found.
enum Read {
    Settings(Config),
    /// No file: the defaults, and Save makes it.
    Missing,
    /// The file does not parse: its bytes are the baseline, so only an explicit replace writes.
    Unreadable,
    /// The file could not be read at all: the system's words.
    Failed(String),
}

/// Why a save of the processing settings did not happen.
enum NotWritten {
    /// The file holds bytes Splat did not write: they stay.
    Outside,
    /// The file Splat read or wrote is gone.
    Gone,
    Failed(String),
}

#[cfg(not(any(test, feature = "test-support")))]
impl Default for Store {
    fn default() -> Self {
        Self {
            path: directories::ProjectDirs::from("", "", "splat")
                .map(|dirs| dirs.config_dir().join("session-processing.json")),
            baseline: None,
        }
    }
}

impl Store {
    /// The file's name, as the DM's messages say it: its name, never the computer's path.
    fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "The settings file".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    fn load(&mut self) -> Read {
        let Some(path) = &self.path else {
            return Read::Settings(Config::default());
        };
        match fs::read(path) {
            Ok(bytes) => {
                let read = serde_json::from_slice(&bytes);
                self.baseline = Some(bytes);
                match read {
                    Ok(config) => Read::Settings(config),
                    Err(_) => Read::Unreadable,
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.baseline = None;
                Read::Missing
            }
            Err(e) => Read::Failed(splat_content::file_fault::on_read(path)(e)),
        }
    }

    /// The one write of the file: only while it still holds the bytes Splat last read or wrote.
    /// Fields that Splat does not know (written by another version or by hand) stay as they are.
    fn save(&mut self, config: &Config) -> Result<(), NotWritten> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let now = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(NotWritten::Failed(
                    splat_content::file_fault::on_read(path)(e),
                ));
            }
        };
        if now.is_none() && self.baseline.is_some() {
            return Err(NotWritten::Gone);
        }
        if now != self.baseline {
            return Err(NotWritten::Outside);
        }
        let mut object = self
            .baseline
            .as_deref()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Map<_, _>>(bytes).ok())
            .unwrap_or_default();
        let Ok(serde_json::Value::Object(fields)) = serde_json::to_value(config) else {
            return Err(NotWritten::Failed(
                "The settings could not be written.".into(),
            ));
        };
        object.extend(fields);
        self.baseline = Some(write(path, &object).map_err(NotWritten::Failed)?);
        Ok(())
    }

    /// The DM chose to replace an unreadable file, or to make a gone one again: the file as it
    /// is now becomes the baseline, so the next save writes.
    fn take_as_is(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        self.baseline = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(splat_content::file_fault::on_read(path)(e)),
        };
        Ok(())
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "the processing settings are in the user config folder, outside every campaign"
)]
fn write(
    path: &Path,
    object: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<u8>, String> {
    let parent = path.parent().ok_or("No parent folder")?;
    fs::create_dir_all(parent).map_err(splat_content::file_fault::on_make_folder(parent))?;
    let bytes = serde_json::to_vec_pretty(object).map_err(|e| e.to_string())?;
    let saving = splat_content::file_fault::on_write(path);
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(&saving)?;
    temp.write_all(&bytes).map_err(&saving)?;
    temp.persist(path).map_err(|e| saving(e.error))?;
    Ok(bytes)
}

/// The settings file against what Splat last read or wrote (`docs/design-system.md`, How
/// settings apply): one state, and the reads, `save_settings`, `save_key` and the footer's
/// choices are its moves (`ProcessingSettings::read_file`, `write_settings`, `file_choice`).
/// A write happens only in `InStep`, so no Save writes over words that Splat did not show.
#[derive(Clone, Debug, Default, PartialEq)]
enum FileState {
    /// The file holds what Splat last read or wrote (or there is none yet).
    #[default]
    InStep,
    /// The file does not parse. It stays until a read works or the DM chooses to replace it.
    Unreadable,
    /// The file could not be read: the system's words.
    Failed(String),
    /// The file Splat read or wrote is gone. Save waits until the DM chooses to make it again.
    Gone,
    /// Fields that the DM and an outside edit both changed, each with the file's value. Save
    /// waits until the DM chooses whose words stay.
    Conflict(Vec<(String, serde_json::Value)>),
}

/// A conflict still needs a choice after a restart, even if the file did not change again.
#[derive(serde::Serialize, serde::Deserialize)]
struct Edit {
    before: serde_json::Value,
    mine: serde_json::Value,
    conflict: bool,
}

type Edits = std::collections::BTreeMap<String, Edit>;

fn fields(config: &Config) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::to_value(config) {
        Ok(serde_json::Value::Object(fields)) => fields,
        _ => serde_json::Map::new(),
    }
}

/// The DM's words for a field of the settings file.
fn field_words(field: &str) -> &str {
    match field {
        "input" => "Input",
        "speech_url" => "Speech address",
        "speech_model" => "Speech model",
        "provider" => "Transcript and summary service",
        "llm_url" => "Transcript and summary address",
        "llm_model" => "Transcript and summary model",
        "speech_key_for" | "llm_key_for" => "Key service",
        "clean_prompt" => "First pass instructions",
        "review_prompt" => "Second pass instructions",
        other => other,
    }
}

/// A key the DM is typing, and whether one is saved.
#[derive(Default)]
struct KeyField {
    typing: String,
    saved: bool,
    error: Option<String>,
}

impl Drop for KeyField {
    fn drop(&mut self) {
        self.typing.zeroize();
    }
}

/// A key Splat holds for this run of the app (the keyring did not keep it), together with the
/// service it was saved for: one value, so a held key goes only to its own service.
struct HeldKey {
    key: Zeroizing<String>,
    service: String,
}

enum Reply {
    Saved(KeySlot, Result<(), String>),
    Forgot(KeySlot, Result<(), String>),
    Found(KeySlot, bool),
}

#[derive(Default)]
pub struct ProcessingSettings {
    store: Store,
    /// The settings as saved: what recording and processing use (`in_use`). The Settings form
    /// never reads them: its view reads only the draft.
    saved: Config,
    /// The tab's form (`docs/design-system.md`, How settings apply): every edit goes through
    /// `edit`, which changes only this draft, and `save_settings` is the one write of it. A
    /// setting added to `Config` is in the draft and its save row with no more code.
    draft: Config,
    /// The last Save wrote the draft, and nothing changed since: the save row says `Saved`.
    just_saved: bool,
    /// The settings file against what Splat last read or wrote.
    file: FileState,
    /// A recording is live, so a new input cannot apply to it.
    pub recording_now: bool,
    pub focus_input: bool,
    pub focus_speech_key: bool,
    started: bool,
    save_error: Option<String>,
    probe: Option<Probe>,
    probing: Option<mpsc::Receiver<Probe>>,
    probed: Option<std::time::Instant>,
    codex_found: bool,
    speech_key: KeyField,
    llm_key: KeyField,
    replies: Option<(mpsc::Sender<Reply>, mpsc::Receiver<Reply>)>,
    /// A failed save to the keyring keeps the key for this run of the app only.
    held_speech_key: Option<HeldKey>,
    held_llm_key: Option<HeldKey>,
    /// `Reset` of an instruction: the DM's words it replaced, with Undo
    /// (`view::PromptReset`). It ends with the DM's next edit of that instruction, its next
    /// Reset, its Undo, Discard, and a read of the file that replaces the instruction.
    prompt_resets: crate::design::Results<view::Prompt, view::PromptReset>,
    /// `Discard` of the form: the draft it dropped, with Undo (`view::FormDiscard`). It ends at
    /// the form's next edit, Save, Discard, and any read of the file.
    discards: crate::design::Results<view::RecordingForm, view::FormDiscard>,
}

impl ProcessingSettings {
    fn start(&mut self, ctx: &StateContext) {
        if self.started {
            return;
        }
        self.started = true;
        self.read_file();
        self.probing = Some(recording::probe());
        // Test builds behave the same on every computer.
        self.codex_found = cfg!(any(test, feature = "test-support")) || recording::on_path("codex");
        let (tx, rx) = mpsc::channel();
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            let (tx, ctx) = (tx.clone(), ctx.waker());
            credentials::in_background(move || {
                let found = credentials::load_key(slot).is_ok_and(|key| key.is_some());
                let _ = tx.send(Reply::Found(slot, found));
                ctx.request_repaint();
            });
        }
        self.replies = Some((tx, rx));
    }

    /// The settings in use by recording and processing: the saved ones, never the form's.
    pub fn in_use(&self) -> &Config {
        &self.saved
    }

    /// Look again for recorders and inputs. A microphone can be plugged in at any time.
    pub fn look_again(&mut self) {
        if self.probing.is_none() {
            self.probing = Some(recording::probe());
            self.probed = Some(std::time::Instant::now());
        }
    }

    pub fn poll(&mut self, ctx: &StateContext) {
        self.start(ctx);
        // The table is waiting while a chosen input is missing, so keep looking.
        if self.input_missing()
            && self
                .probed
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(5))
        {
            self.look_again();
        }
        if let Some(found) = self.probing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.probe = Some(found);
            self.probing = None;
        } else if self.probing.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let Some(replies) = self.replies.take() else {
            return;
        };
        while let Ok(reply) = replies.1.try_recv() {
            match reply {
                Reply::Found(slot, found) => self.field(slot).saved = found,
                Reply::Saved(slot, result) => {
                    let field = self.field(slot);
                    field.saved = result.is_ok();
                    field.error = result.err();
                }
                Reply::Forgot(slot, result) => {
                    let field = self.field(slot);
                    field.saved = result.is_err();
                    field.error = result.err();
                }
            }
        }
        self.replies = Some(replies);
    }

    fn field(&mut self, slot: KeySlot) -> &mut KeyField {
        match slot {
            KeySlot::Speech => &mut self.speech_key,
            KeySlot::Llm => &mut self.llm_key,
        }
    }

    fn held(&mut self, slot: KeySlot) -> &mut Option<HeldKey> {
        match slot {
            KeySlot::Speech => &mut self.held_speech_key,
            KeySlot::Llm => &mut self.held_llm_key,
        }
    }

    /// The held key of `slot`, only while the settings in use name its service.
    fn held_for_use(&self, slot: KeySlot) -> Option<&HeldKey> {
        let (held, url) = match slot {
            KeySlot::Speech => (&self.held_speech_key, &self.saved.speech_url),
            KeySlot::Llm => (&self.held_llm_key, &self.saved.llm_url),
        };
        held.as_ref().filter(|held| held.service == *url)
    }

    pub fn tool(&self) -> Option<recording::Tool> {
        self.probe.as_ref().and_then(|probe| probe.tool)
    }

    /// Still looking for a recorder, so the app cannot yet say there is none.
    pub fn probing(&self) -> bool {
        self.probing.is_some()
    }

    /// The input to record from: the DM's saved choice, if the recorder can use one.
    pub fn input(&self) -> Option<&str> {
        self.saved
            .input
            .as_deref()
            .filter(|_| self.tool().is_some_and(recording::Tool::can_choose_input))
    }

    /// The chosen input is gone. Recording stops here, not on another microphone.
    pub fn input_missing(&self) -> bool {
        let chosen = self.input();
        let inputs = self.probe.as_ref().map_or(&[][..], |probe| &probe.inputs);
        chosen.is_some_and(|name| !inputs.iter().any(|input| input.name == name))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_input(&mut self, name: &str) {
        self.saved.input = Some(name.to_owned());
        self.draft.input = Some(name.to_owned());
    }

    /// Both keys saved for the services chosen now, as after the DM saved them in Settings.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_keys(&mut self) {
        self.speech_key.saved = true;
        self.llm_key.saved = true;
        self.saved.speech_key_for = self.saved.speech_url.clone();
        self.saved.llm_key_for = self.saved.llm_url.clone();
        self.draft = self.saved.clone();
    }

    /// A key for the service in use. A key saved or held for another service does not count,
    /// because it must never be sent to a different company.
    pub fn has_key(&self, slot: KeySlot) -> bool {
        let (saved, fits) = match slot {
            KeySlot::Speech => (self.speech_key.saved, self.saved.speech_key_fits()),
            KeySlot::Llm => (self.llm_key.saved, self.saved.llm_key_fits()),
        };
        (saved && fits) || self.held_for_use(slot).is_some()
    }

    /// The first thing that stops Process. A service on this computer needs no key.
    pub fn problem(&self) -> Option<String> {
        self.saved.problem().or_else(|| {
            let codex = self.saved.provider == Provider::CodexCli;
            if !self.has_key(KeySlot::Speech) && !super::is_local(&self.saved.speech_url) {
                Some("Save an API key for this speech service in Settings.".into())
            } else if codex && !self.codex_found {
                Some("The codex command was not found. Install Codex, or choose another transcript and summary service in Settings.".into())
            } else if !codex && !self.has_key(KeySlot::Llm) && !super::is_local(&self.saved.llm_url) {
                Some("Save an API key for the transcript and summary service in Settings.".into())
            } else {
                None
            }
        })
    }

    /// A copy of any key held only for this run, for the service in use. Keys in the keyring
    /// load on the worker.
    pub fn held_keys(&self) -> (Option<Zeroizing<String>>, Option<Zeroizing<String>>) {
        (
            self.held_for_use(KeySlot::Speech)
                .map(|held| held.key.clone()),
            self.held_for_use(KeySlot::Llm).map(|held| held.key.clone()),
        )
    }

    /// Why a write must wait for the DM: the file's state in words, or `None` in step.
    fn file_wait(&self) -> Option<&'static str> {
        match self.file {
            FileState::InStep => None,
            FileState::Unreadable | FileState::Failed(_) => {
                Some("Read the settings file again, or replace it, first.")
            }
            FileState::Gone => Some("Make the settings file again first."),
            FileState::Conflict(_) => Some("Choose whose words stay below first."),
        }
    }

    /// The one write of the settings file: `settings(saved)` replace it while it is in step
    /// and still holds the bytes Splat last read or wrote; `saved` is the settings in use. When
    /// the file changed outside Splat, Splat reads it again (`read_file`): with nothing that
    /// waits for the DM, it writes once more over what it just read, so the outside words stay
    /// and only the DM's changes go on top. Otherwise nothing is written, and the file's state
    /// says what waits for the DM. The settings written, on success.
    fn write_settings(&mut self, settings: impl Fn(&Self) -> Config) -> Result<Config, ()> {
        for _ in 0..2 {
            if self.file != FileState::InStep {
                return Err(());
            }
            let config = settings(self);
            match self.store.save(&config) {
                Ok(()) => {
                    self.save_error = None;
                    return Ok(config);
                }
                Err(NotWritten::Outside) => {
                    self.save_error = None;
                    self.read_file();
                }
                Err(NotWritten::Gone) => {
                    self.save_error = None;
                    self.file = FileState::Gone;
                    return Err(());
                }
                Err(NotWritten::Failed(error)) => {
                    self.save_error = Some(error);
                    return Err(());
                }
            }
        }
        Err(())
    }

    /// Keep only edits to the settings form. The key fields, held keys, and raw settings
    /// file (which can include fields Splat does not recognise) never enter recovery.
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        use splat_content::recovery::key::RECORDING as KEY;
        if !self.started {
            return;
        }
        if let Some((had_file, edits)) = drafts.restore::<(bool, Edits)>(KEY) {
            self.apply_edits(edits);
            if had_file
                && self.store.baseline.is_none()
                && !matches!(self.file, FileState::Failed(_))
            {
                self.file = FileState::Gone;
            }
        }
        let had_file = self.store.baseline.is_some() || self.file == FileState::Gone;
        drafts.keep(
            KEY,
            self.settings_unsaved().then(|| (had_file, self.edits())),
        );
    }

    fn edits(&self) -> Edits {
        let mut old = fields(&self.saved);
        fields(&self.draft)
            .into_iter()
            .filter_map(|(field, mine)| {
                let before = old.remove(&field).unwrap_or_default();
                let conflict = matches!(&self.file, FileState::Conflict(choices)
                if choices.iter().any(|(key, _)| key == &field));
                (before != mine).then_some((
                    field,
                    Edit {
                        before,
                        mine,
                        conflict,
                    },
                ))
            })
            .collect()
    }

    /// Read the settings file, and set the form over it. Each field only the DM changed keeps
    /// the DM's value; each field only the file changed takes the file's; a field both changed
    /// differently waits for the DM's choice (`FileState::Conflict`). An instruction the file
    /// replaced ends its Reset's Undo, and any read ends Discard's Undo.
    fn read_file(&mut self) {
        let file = match self.store.load() {
            Read::Settings(file) => file,
            Read::Missing => Config::default(),
            Read::Unreadable => {
                self.file = FileState::Unreadable;
                return;
            }
            Read::Failed(error) => {
                self.file = FileState::Failed(error);
                return;
            }
        };
        self.discards.owner_changed(&view::RecordingForm);
        let edits = self.edits();
        self.saved = file;
        self.file = FileState::InStep;
        self.apply_edits(edits);
    }

    fn apply_edits(&mut self, mut edits: Edits) {
        let mut merged = fields(&self.saved);
        for prompt in [view::Prompt::Clean, view::Prompt::Review] {
            if !edits.contains_key(prompt.field())
                && merged[prompt.field()].as_str() != Some(self.prompt(prompt))
            {
                self.prompt_resets.owner_changed(&prompt);
            }
        }
        let mut conflicts = Vec::new();
        for (field, theirs) in &mut merged {
            // Only Save key can set the service a key belongs to.
            if field.ends_with("_key_for") {
                continue;
            }
            if let Some(edit) = edits.remove(field)
                && *theirs != edit.mine
            {
                if edit.conflict || edit.before != *theirs {
                    conflicts.push((field.clone(), theirs.clone()));
                }
                *theirs = edit.mine;
            }
        }
        if let Ok(draft) = serde_json::from_value(serde_json::Value::Object(merged)) {
            self.draft = draft;
        }
        if !conflicts.is_empty() && self.file == FileState::InStep {
            self.file = FileState::Conflict(conflicts);
        }
    }

    /// A choice in the footer about the settings file: each one is a move of `FileState`.
    fn file_choice(&mut self, press: view::Press) {
        match (&self.file, press) {
            (FileState::Unreadable | FileState::Failed(_), view::Press::ReadAgain) => {
                self.read_file();
            }
            (FileState::Unreadable, view::Press::Replace)
            | (FileState::Gone, view::Press::MakeAgain) => match self.store.take_as_is() {
                Ok(()) => {
                    self.file = FileState::InStep;
                    self.save_settings_now();
                }
                Err(error) => self.save_error = Some(error),
            },
            (FileState::Conflict(conflicts), view::Press::UseFile) => {
                let conflicts = conflicts.clone();
                if let Ok(serde_json::Value::Object(mut fields)) = serde_json::to_value(&self.draft)
                {
                    for (field, theirs) in conflicts {
                        for prompt in [view::Prompt::Clean, view::Prompt::Review] {
                            if field == prompt.field() {
                                self.prompt_resets.owner_changed(&prompt);
                            }
                        }
                        fields.insert(field, theirs);
                    }
                    if let Ok(draft) = serde_json::from_value(serde_json::Value::Object(fields)) {
                        self.draft = draft;
                    }
                }
                self.file = FileState::InStep;
            }
            (FileState::Conflict(_), view::Press::KeepMine) => self.file = FileState::InStep,
            _ => {}
        }
    }

    /// Settings kept in this file, for a test of the outside-change walk.
    #[cfg(test)]
    fn in_file(path: PathBuf) -> Self {
        let mut settings = Self {
            store: Store {
                path: Some(path),
                baseline: None,
            },
            ..Self::default()
        };
        settings.read_file();
        settings.started = true;
        settings
    }

    /// Round 27 FI7: the Recording tab's notices sit in its message footer, so the form never
    /// moves when one comes or goes (the DM fills the last missing value, a save fails). Round
    /// 28 FM11: so does the notice that a new input waits for the next recording.
    fn messages<'f>(
        &self,
        frame: &'f crate::design::outcome::PaneFrame,
    ) -> Messages<'f, view::Press> {
        use crate::design::outcome::{Choice, MessageChoice};
        let mut messages = Messages::new();
        if let Some(shown) = self.discards.get(&view::RecordingForm) {
            messages.kept(shown.outcome(frame, |_| view::FormDiscard::outcome()));
        }
        for prompt in [view::Prompt::Clean, view::Prompt::Review] {
            if let Some(shown) = self.prompt_resets.get(&prompt) {
                messages.kept(shown.outcome(frame, |reset| reset.outcome()));
            }
        }
        let name = self.store.name();
        match &self.file {
            FileState::InStep => {}
            FileState::Unreadable | FileState::Failed(_) => {
                let words = match &self.file {
                    FileState::Failed(error) => error.clone(),
                    _ => format!("{name} could not be read."),
                };
                messages.outcome(
                    FaultMessage::new(&SettingsFault::Unreadable(&words))
                        .choice(Choice::new(
                            MessageChoice::Choice("Read it again"),
                            view::Press::ReadAgain,
                        ))
                        .choice(Choice::new(
                            MessageChoice::Lose("Replace it with these settings"),
                            view::Press::Replace,
                        )),
                );
            }
            FileState::Gone => {
                messages.outcome(FaultMessage::new(&SettingsFault::Gone(&name)).choice(
                    Choice::new(
                        MessageChoice::Choice("Make it again"),
                        view::Press::MakeAgain,
                    ),
                ));
            }
            FileState::Conflict(conflicts) => {
                let words = conflicts
                    .iter()
                    .map(|(field, theirs)| {
                        let theirs = match theirs {
                            serde_json::Value::String(text) => text.clone(),
                            serde_json::Value::Null => "nothing".to_owned(),
                            other => other.to_string(),
                        };
                        let short: String = theirs.chars().take(60).collect();
                        let more = if short.len() < theirs.len() {
                            "…"
                        } else {
                            ""
                        };
                        format!(
                            "{} in the file: \u{201c}{short}{more}\u{201d}",
                            field_words(field)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                messages.outcome(
                    FaultMessage::new(&SettingsFault::Conflict(&words))
                        .choice(Choice::new(
                            MessageChoice::Choice("Keep mine"),
                            view::Press::KeepMine,
                        ))
                        .choice(Choice::new(
                            MessageChoice::Lose("Use the file\u{2019}s words"),
                            view::Press::UseFile,
                        )),
                );
            }
        }
        if let Some(error) = &self.save_error {
            messages.outcome(FaultMessage::new(&SettingsFault::NotSaved(error)));
        }
        match &self.probe {
            Some(Probe { tool: None, .. }) => {
                messages.outcome(FaultMessage::new(&SettingsFault::NoRecorder));
            }
            Some(Probe {
                tool: Some(tool), ..
            }) if tool.can_choose_input() && self.recording_now => {
                messages.outcome(Notice::new(crate::sentence!(
                    "A new input applies to the next recording. Stop and record again to use it."
                )));
            }
            _ => {}
        }
        if let Some(problem) = self.problem() {
            let problem = if problem.starts_with("Save an API key for this speech service") {
                let host = super::host(&self.saved.speech_url);
                format!(
                    "Save an {} key under Speech service.",
                    if host == "api.openai.com" {
                        "OpenAI"
                    } else {
                        &host
                    }
                )
            } else {
                problem.replace(" in Settings", "")
            };
            messages.outcome(Notice::new(crate::sentence!(
                "You cannot process yet. {}.",
                problem.trim_end_matches('.')
            )));
        }
        messages
    }
}

#[path = "settings/view.rs"]
pub mod view;

/// The service a key was saved for, by its address.
fn key_service_name(saved_for: &str) -> &str {
    if saved_for.contains("api.openai.com") {
        "OpenAI"
    } else if saved_for.contains("anthropic.com") {
        "Anthropic"
    } else if saved_for.contains("groq.com") {
        "Groq"
    } else if saved_for.contains("googleapis.com") {
        "Gemini"
    } else if saved_for.contains("openrouter.ai") {
        "OpenRouter"
    } else {
        saved_for
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("this service")
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes the settings file and an outside edit in a temporary folder"
    )]
    use super::view::Prompt;
    use super::*;

    /// The Undo of the newest Reset, as its footer line gives it.
    fn undo(settings: &mut ProcessingSettings, prompt: Prompt) {
        let ticket = settings
            .prompt_resets
            .get(&prompt)
            .expect("a Reset result")
            .ticket_for_caller_test();
        settings.footer_press(crate::design::outcome::Press {
            id: view::Press::UndoReset(prompt),
            ticket: Some(ticket),
        });
    }

    /// A footer press of `id`, with the ticket of the kept line that offers it, if any.
    fn press(settings: &mut ProcessingSettings, id: view::Press) {
        let ticket = match id {
            view::Press::UndoDiscard => Some(
                settings
                    .discards
                    .get(&view::RecordingForm)
                    .expect("a Discard result")
                    .ticket_for_caller_test(),
            ),
            _ => None,
        };
        settings.footer_press(crate::design::outcome::Press { id, ticket });
    }

    /// The footer's words, in one string.
    fn footer(settings: &ProcessingSettings) -> String {
        settings
            .footer_lines()
            .into_iter()
            .map(|line| line.words)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One rule (How settings apply): an edit, a Reset and its Undo change only the draft; Save
    /// is the one write, and it writes only over the bytes Splat read. A file changed outside
    /// Splat keeps its words: fields changed on one side merge, a field changed on both waits
    /// for the DM's choice, a field Splat does not know stays, an unreadable file stays until
    /// it reads or the DM replaces it, and a gone file is made again only when the DM says so.
    #[test]
    fn edits_wait_for_save_and_a_save_keeps_an_outside_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-processing.json");
        let read =
            |path: &Path| -> Config { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
        let outside = |path: &Path, change: &dyn Fn(&mut serde_json::Value)| {
            let mut value: serde_json::Value =
                serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            change(&mut value);
            fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        };
        let mut settings = ProcessingSettings::in_file(path.clone());
        settings.set_prompt(Prompt::Clean, "My first pass words.");
        let mut drafts = splat_content::recovery::Drafts::new(None);
        settings.speech_key.typing = "private-key-input".into();
        settings.held_llm_key = Some(HeldKey {
            key: Zeroizing::new("private-key-in-use".into()),
            service: "my service".into(),
        });
        settings.recover(&mut drafts);
        let bytes = serde_json::to_string(&drafts).unwrap();
        assert!(!bytes.contains("private-key"));
        drafts.restart();
        let mut settings = ProcessingSettings::in_file(path.clone());
        settings.recover(&mut drafts);
        assert_eq!(settings.prompt(Prompt::Clean), "My first pass words.");
        assert_ne!(settings.in_use().clean_prompt, "My first pass words.");
        assert!(!path.exists(), "an edit writes nothing");
        assert!(settings.settings_unsaved());
        settings.save_settings();
        settings.recover(&mut drafts);
        assert!(drafts.is_empty());
        assert_eq!(read(&path).clean_prompt, "My first pass words.");
        // Saved is the word of a draft with no change only.
        assert_eq!(
            settings.settings_state().word(),
            crate::design::save_row::SaveWord::Saved
        );
        // A Reset and its Undo stay in the draft. The Undo writes nothing: an editor's bytes
        // put on disk before it are the file's bytes after it.
        settings.reset_prompt(Prompt::Clean);
        assert_ne!(settings.prompt(Prompt::Clean), "My first pass words.");
        assert_eq!(read(&path).clean_prompt, "My first pass words.");
        outside(&path, &|value| {
            value["llm_model"] = "edited-before-undo".into()
        });
        let before_undo = fs::read(&path).unwrap();
        undo(&mut settings, Prompt::Clean);
        assert_eq!(settings.prompt(Prompt::Clean), "My first pass words.");
        assert!(settings.prompt_resets.get(&Prompt::Clean).is_none());
        assert_eq!(
            fs::read(&path).unwrap(),
            before_undo,
            "the Undo wrote nothing"
        );
        // The DM changes the speech model; meanwhile an editor changes the second pass and adds
        // a field Splat does not know. One Save keeps both sides: the fields merge.
        settings.set_setting(view::Setting::SpeechModel, "whisper-table");
        outside(&path, &|value| {
            value["review_prompt"] = "Edited in the file.".into();
            value["later_setting"] = 7.into();
        });
        settings.save_settings();
        let on_disk = read(&path);
        assert_eq!(
            on_disk.review_prompt, "Edited in the file.",
            "the outside edit stays"
        );
        assert_eq!(on_disk.llm_model, "edited-before-undo");
        assert_eq!(
            on_disk.speech_model, "whisper-table",
            "and the DM's change is saved"
        );
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["later_setting"], 7, "a field Splat does not know stays");
        assert_eq!(settings.prompt(Prompt::Review), "Edited in the file.");
        assert!(settings.save_error.is_none());
        // The same field changed on both sides: Save writes nothing, and the footer shows the
        // file's words beside the form's until the DM chooses.
        settings.set_setting(view::Setting::SpeechModel, "whisper-mine");
        settings.recover(&mut drafts);
        outside(&path, &|value| {
            value["speech_model"] = "whisper-theirs".into()
        });
        let theirs = fs::read(&path).unwrap();
        // A conflict survives a second crash even though the file did not change again.
        for _ in 0..2 {
            drafts.restart();
            settings = ProcessingSettings::in_file(path.clone());
            settings.recover(&mut drafts);
            assert_eq!(settings.in_use().speech_model, "whisper-theirs");
            assert!(settings.settings_state().save_blocked().is_some());
        }
        settings.save_settings();
        assert_eq!(
            fs::read(&path).unwrap(),
            theirs,
            "Save waits for the choice"
        );
        assert!(
            footer(&settings).contains("whisper-theirs"),
            "{}",
            footer(&settings)
        );
        assert_eq!(settings.setting(view::Setting::SpeechModel), "whisper-mine");
        assert!(settings.settings_state().save_blocked().is_some());
        press(&mut settings, view::Press::UseFile);
        assert_eq!(
            settings.setting(view::Setting::SpeechModel),
            "whisper-theirs"
        );
        settings.set_setting(view::Setting::SpeechModel, "whisper-mine");
        outside(&path, &|value| {
            value["speech_model"] = "whisper-again".into()
        });
        settings.save_settings();
        press(&mut settings, view::Press::KeepMine);
        settings.save_settings();
        assert_eq!(
            read(&path).speech_model,
            "whisper-mine",
            "Keep mine, then Save, writes"
        );
        // A file that does not parse stays until it reads or the DM replaces it.
        settings.set_setting(view::Setting::SpeechModel, "whisper-large");
        fs::write(&path, b"{ not settings").unwrap();
        settings.save_settings();
        settings.save_settings();
        assert_eq!(
            fs::read(&path).unwrap(),
            b"{ not settings",
            "no Save writes over it"
        );
        assert!(
            footer(&settings).contains("session-processing.json"),
            "the file is named"
        );
        press(&mut settings, view::Press::ReadAgain);
        assert_eq!(fs::read(&path).unwrap(), b"{ not settings");
        press(&mut settings, view::Press::Replace);
        assert_eq!(
            read(&path).speech_model,
            "whisper-large",
            "Replace writes the form"
        );
        // A gone file: Save says so, and makes it again only on the DM's choice.
        settings.set_setting(view::Setting::LlmModel, "after-delete");
        fs::remove_file(&path).unwrap();
        settings.save_settings();
        assert!(
            !path.exists(),
            "Save does not make a gone file again by itself"
        );
        assert!(
            footer(&settings).contains("is gone"),
            "{}",
            footer(&settings)
        );
        press(&mut settings, view::Press::MakeAgain);
        assert_eq!(read(&path).llm_model, "after-delete");
        // A write that fails keeps the draft, says Not saved, and changes nothing in use.
        settings.set_setting(view::Setting::SpeechModel, "whisper-failed");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        settings.save_settings();
        assert_eq!(
            settings.setting(view::Setting::SpeechModel),
            "whisper-failed"
        );
        assert_eq!(settings.in_use().speech_model, "whisper-large");
        assert_eq!(
            settings.settings_state().word(),
            crate::design::save_row::SaveWord::NotSaved
        );
        // Discard puts the saved settings back in the form, with one Undo of the whole draft.
        settings.discard_settings();
        assert_eq!(
            settings.setting(view::Setting::SpeechModel),
            "whisper-large"
        );
        assert!(!settings.settings_unsaved());
        press(&mut settings, view::Press::UndoDiscard);
        assert_eq!(
            settings.setting(view::Setting::SpeechModel),
            "whisper-failed",
            "Undo brings the discarded draft back"
        );
        settings.discard_settings();
        settings.set_setting(view::Setting::LlmModel, "a new edit");
        assert!(
            settings.discards.get(&view::RecordingForm).is_none(),
            "the next edit ends the Undo"
        );
    }

    /// A key goes only to the service it was saved for. A Save key that cannot write the
    /// settings file changes nothing: the key in use stays, and the typed key waits for a retry.
    #[test]
    fn a_refused_save_key_keeps_the_key_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-processing.json");
        let ctx = StateContext::new();
        let mut settings = ProcessingSettings::in_file(path.clone());
        let (first, _, first_url, _) = SPEECH_CHOICES[0];
        settings.choose_service(KeySlot::Speech, first);
        settings.save_settings();
        settings.set_key_typing(KeySlot::Speech, "key-of-a");
        settings.save_key(KeySlot::Speech, &ctx);
        assert_eq!(
            settings.held_keys().0.as_deref().map(String::as_str),
            Some("key-of-a")
        );
        // The DM chooses another service in the form and types its key; the write fails.
        let other = SPEECH_CHOICES
            .iter()
            .find(|(_, _, url, _)| *url != first_url)
            .expect("two speech services")
            .0;
        settings.choose_service(KeySlot::Speech, other);
        settings.set_key_typing(KeySlot::Speech, "key-of-b");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        settings.save_key(KeySlot::Speech, &ctx);
        assert_eq!(
            settings.held_keys().0.as_deref().map(String::as_str),
            Some("key-of-a"),
            "the key in use is still A's, for A's service"
        );
        assert_eq!(settings.key_view(KeySlot::Speech).typing, "key-of-b");
        assert_eq!(settings.in_use().speech_key_for, first_url);
    }
}
