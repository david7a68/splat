//! Settings for recording and processing: which input, which speech service, which LLM.
//! The choices live in a small file beside the settings file. Keys live in the keyring.
use super::{
    ANTHROPIC_MODEL, ANTHROPIC_URL, CODEX_MODEL, Config, KeyService, OPENAI_SPEECH_MODEL,
    OPENAI_URL, Provider,
};
use crate::state_context::{StateContext, Waker};
use crate::{
    credentials::{self, KeySlot, Keyring, Listing, ProcessingKey, Stamp, UnboundKey},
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
    /// A short description of what the DM and an outside edit both changed.
    Conflict(&'a str),
    /// A change was not saved: the system's words.
    NotSaved(&'a str),
    /// No recorder is installed on this computer.
    NoRecorder,
    /// The keyring did not save a key. Splat holds the key until it closes.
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
                .then(sentence!("Splat keeps this key until it closes. An older key may still be saved.")),
            Self::KeyForAnother { owner, target } => sentence!(
                "This key is for {}, so Splat will not send it to {}.",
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
/// settings apply): one state, and the reads, `save_settings` and the footer's
/// choices are its moves (`ProcessingSettings::read_file`, `write_settings`, `file_choice`).
/// Only an explicit repair can replace an unreadable file or recreate a missing one.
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

/// A repair applies only to the state the DM saw. Asking about keys must not
/// acknowledge a file warning until the actual write succeeds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FormWrite {
    Save,
    Replace,
    MakeAgain,
}

impl FormWrite {
    fn applies(self, file: &FileState) -> bool {
        matches!(
            (self, file),
            (Self::Save, FileState::InStep)
                | (Self::Replace, FileState::Unreadable)
                | (Self::MakeAgain, FileState::Gone)
        )
    }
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

fn value_words(value: &serde_json::Value) -> &str {
    value.as_str().unwrap_or("nothing")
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

/// A field changes identity with its service. A confirmation also depends on the
/// intervening edits, which must not reset the text editor's own Undo history.
#[derive(Default)]
struct KeyField {
    typing: String,
    revision: u64,
    edits: u64,
    directory: Directory,
    services: Vec<KeyState>,
    /// Which part of the last form Save this field reports on.
    submitted: Option<KeyService>,
}

type KeyReply<T> = mpsc::Receiver<Result<T, String>>;

fn key_task<T: Send + 'static>(
    wake: &Waker,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> KeyReply<T> {
    let (tx, rx) = mpsc::channel();
    let wake = wake.clone();
    credentials::in_background(move || {
        let _ = tx.send(work());
        wake.request_repaint();
    });
    rx
}

fn reply<T>(rx: &KeyReply<T>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Some(Err("The keyring stopped responding.".into()))
        }
    }
}

#[derive(Default)]
enum Directory {
    #[default]
    Ready,
    Checking(KeyReply<Listing<(KeyService, Stamp)>>),
    Unbound(UnboundKey),
    Unavailable(String),
    RemovingUnbound(KeyReply<()>),
}

/// A failed save keeps a temporary key for exactly its own service, and remembers
/// the saved version underneath. Removing the temporary one exposes the old one.
enum KeyState {
    Saved(KeyService, Stamp),
    Saving(Option<Stamp>, ProcessingKey, KeyReply<Stamp>),
    Held(Option<Stamp>, ProcessingKey, String),
    Removing(KeyService, Stamp, KeyReply<()>),
    RemoveFailed(KeyService, Stamp, String),
}

impl KeyState {
    /// A temporary key is its own source of identity, even while the save is pending.
    fn service(&self) -> &KeyService {
        match self {
            Self::Saved(owner, _) | Self::Removing(owner, ..) | Self::RemoveFailed(owner, ..) => {
                owner
            }
            Self::Saving(_, key, _) | Self::Held(_, key, _) => key.service(),
        }
    }

    fn usable(&self) -> bool {
        matches!(self, Self::Saved(..) | Self::Saving(..) | Self::Held(..))
    }

    fn stamp(&self) -> Option<Stamp> {
        match self {
            Self::Saved(_, stamp)
            | Self::Removing(_, stamp, _)
            | Self::RemoveFailed(_, stamp, _) => Some(*stamp),
            Self::Saving(stamp, ..) | Self::Held(stamp, ..) => *stamp,
        }
    }

    fn held(&self) -> Option<&ProcessingKey> {
        match self {
            Self::Saving(_, key, _) | Self::Held(_, key, _) => Some(key),
            _ => None,
        }
    }

    fn writing(&self) -> bool {
        matches!(self, Self::Saving(..) | Self::Removing(..))
    }

    /// False only when a removal finished. Each operation owns its reply channel.
    fn keep(&mut self) -> bool {
        match self {
            Self::Saving(previous, key, rx) => {
                if let Some(result) = reply(rx) {
                    *self = match result {
                        Ok(stamp) => Self::Saved(key.service().clone(), stamp),
                        Err(error) => Self::Held(*previous, key.clone(), error),
                    };
                }
            }
            Self::Removing(owner, stamp, rx) => match reply(rx) {
                Some(Ok(())) => return false,
                Some(Err(error)) => *self = Self::RemoveFailed(owner.clone(), *stamp, error),
                None => {}
            },
            _ => {}
        }
        true
    }
}

impl KeyField {
    fn clear(&mut self) {
        self.typing.zeroize();
        self.revision += 1;
        self.edits += 1;
    }

    fn pasted(&self) -> bool {
        !self.typing.trim().is_empty()
    }

    fn writing(&self) -> bool {
        matches!(self.directory, Directory::RemovingUnbound(_))
            || self.services.iter().any(KeyState::writing)
    }

    fn find(&self, service: &KeyService) -> Option<&KeyState> {
        self.services
            .iter()
            .find(|entry| entry.service() == service)
    }

    fn put(&mut self, state: KeyState) {
        if let Some(entry) = self
            .services
            .iter_mut()
            .find(|entry| entry.service() == state.service())
        {
            *entry = state;
        } else {
            self.services.push(state);
        }
    }

    fn poll(&mut self) {
        match &self.directory {
            Directory::Checking(rx) => {
                if let Some(result) = reply(rx) {
                    self.directory = match result {
                        Ok(Listing::Services(items)) => {
                            self.services = items
                                .into_iter()
                                .map(|(service, stamp)| KeyState::Saved(service, stamp))
                                .collect();
                            Directory::Ready
                        }
                        Ok(Listing::Unbound(key)) => Directory::Unbound(key),
                        Err(error) => Directory::Unavailable(error),
                    };
                }
            }
            Directory::RemovingUnbound(rx) => {
                if let Some(result) = reply(rx) {
                    self.directory = match result {
                        Ok(()) => Directory::Ready,
                        Err(error) => Directory::Unavailable(error),
                    };
                }
            }
            _ => {}
        }
        self.services.retain_mut(KeyState::keep);
    }
}

impl Drop for KeyField {
    fn drop(&mut self) {
        self.typing.zeroize();
    }
}

/// Take the source with the request, then verify the actual key against
/// that request's configuration on the worker. Never fall back to a key
/// still on disk during removal or after a failed replacement.
enum RequestKey {
    None,
    Keyring(KeyService, Stamp),
    Held(ProcessingKey),
}

impl RequestKey {
    fn load(
        self,
        slot: KeySlot,
        config: &Config,
        read: impl FnOnce(&KeyService, Stamp) -> Result<ProcessingKey, String>,
    ) -> Result<Option<Zeroizing<String>>, String> {
        let key = match self {
            Self::None => return Ok(None),
            Self::Held(key) => key,
            Self::Keyring(owner, stamp) => read(&owner, stamp)?,
        };
        key.for_service(slot, config).map(Some).ok_or_else(|| {
            "The saved key changed. Check the service and key in Settings.".to_owned()
        })
    }
}

/// A recording's repair text and the saved service that needs the key.
/// A change in the Settings draft cannot redirect the link.
#[derive(Clone, PartialEq, Eq)]
pub struct SettingsLink {
    words: String,
    key: Option<KeyService>,
}

impl SettingsLink {
    pub fn words(&self) -> &str {
        &self.words
    }

    fn slot(&self) -> Option<KeySlot> {
        self.key.as_ref().map(|key| key.slot)
    }
}

impl std::fmt::Debug for SettingsLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SettingsLink").field(&self.slot()).finish()
    }
}

pub enum RecordingDestination {
    Input,
    Processing(SettingsLink),
}

/// One editor instance. A changed address or provider retires the editor,
/// including any events still in the queue.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    slot: KeySlot,
    revision: u64,
}

impl KeyInput {
    pub fn revision(self) -> u64 {
        self.revision
    }
}

struct ServiceDraft {
    choice: view::ServiceChoice,
    provider: Provider,
    url: String,
    model: String,
}

enum SoundCheck {
    Listening(mpsc::Receiver<Option<bool>>),
    Result(&'static str),
}

#[derive(Default)]
pub struct ProcessingSettings {
    sound: Option<SoundCheck>,
    draft_editor: splat_content::recovery::Editor,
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
    focus: Option<RecordingDestination>,
    /// Non-secret fields only, while switching between presets in this edit.
    choices: Vec<ServiceDraft>,
    started: bool,
    save_error: Option<String>,
    probe: Option<Probe>,
    #[cfg(any(test, feature = "test-support"))]
    recorder_offline: bool,
    probing: Option<mpsc::Receiver<Probe>>,
    probed: Option<std::time::Instant>,
    codex_found: bool,
    vault: Keyring,
    wake: Waker,
    replacing: Option<view::KeyReplacement>,
    speech_key: KeyField,
    llm_key: KeyField,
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
        self.wake = ctx.waker();
        self.read_file();
        self.probing = Some(recording::probe());
        // Test builds behave the same on every computer.
        self.codex_found = cfg!(any(test, feature = "test-support")) || recording::on_path("codex");
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            self.check_keys(slot);
        }
    }

    /// The settings in use by recording and processing: the saved ones, never the form's.
    pub fn in_use(&self) -> &Config {
        &self.saved
    }

    /// Look again for recorders and inputs. A microphone can be plugged in at any time.
    pub fn look_again(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        if self.recorder_offline {
            return;
        }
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
        if let Some(mut found) = self.probing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            found.label_inputs();
            let previous = self.tool();
            self.probe = Some(found);
            self.probing = None;
            if self.tool() != previous || self.missing_input(self.chosen_input()) {
                self.sound = None;
            }
        } else if self.probing.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(SoundCheck::Listening(reply)) = &self.sound {
            let result = match reply.try_recv() {
                Ok(Some(true)) => Some("Heard sound."),
                Ok(Some(false)) => Some("No sound. Check the microphone and try again."),
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    Some("Could not check this input. Refresh and try again.")
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(words) = result {
                self.sound = Some(SoundCheck::Result(words));
            }
        }
        self.speech_key.poll();
        self.llm_key.poll();
    }

    pub fn sound_status(&self) -> Option<&'static str> {
        match &self.sound {
            Some(SoundCheck::Listening(_)) => Some("Listening for two seconds…"),
            Some(SoundCheck::Result(words)) => Some(words),
            None => None,
        }
    }

    pub fn sound_lock(&self) -> Option<&'static str> {
        if self.recording_now {
            Some("A session is recording.")
        } else if self.probing() {
            Some("Looking for recording devices.")
        } else if self.missing_input(self.chosen_input()) {
            Some("The selected input is unavailable. Refresh the device list.")
        } else if matches!(self.sound, Some(SoundCheck::Listening(_))) {
            Some("Already checking this input.")
        } else {
            None
        }
    }

    pub fn check_sound(&mut self, ctx: &StateContext) {
        if self.sound_lock().is_none()
            && let Some(tool) = self.tool()
        {
            let input = self.chosen_input().map(str::to_owned);
            self.sound = Some(SoundCheck::Listening(
                ctx.background(move || tool.check_input(input.as_deref())),
            ));
        }
    }

    fn check_keys(&mut self, slot: KeySlot) {
        let vault = self.vault.clone();
        self.field(slot).directory =
            Directory::Checking(key_task(&self.wake, move || vault.list(slot)));
    }

    fn key(&self, slot: KeySlot) -> &KeyField {
        match slot {
            KeySlot::Speech => &self.speech_key,
            KeySlot::Llm => &self.llm_key,
        }
    }

    fn key_input(&self, slot: KeySlot) -> KeyInput {
        KeyInput {
            slot,
            revision: self.key(slot).revision,
        }
    }

    fn field(&mut self, slot: KeySlot) -> &mut KeyField {
        match slot {
            KeySlot::Speech => &mut self.speech_key,
            KeySlot::Llm => &mut self.llm_key,
        }
    }

    /// Discard, Undo, saves and file merges all change the same input.
    fn swap_draft(&mut self, draft: Config) -> Config {
        if self.draft.input != draft.input {
            self.sound = None;
        }
        std::mem::replace(&mut self.draft, draft)
    }

    fn replace_draft(&mut self, draft: Config) {
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            if self.draft.service(slot) != draft.service(slot) {
                self.field(slot).clear();
            }
        }
        self.swap_draft(draft);
    }

    pub fn tool(&self) -> Option<recording::Tool> {
        self.probe.as_ref().and_then(|probe| probe.tool)
    }

    /// Still looking for a recorder, so the app cannot yet say there is none.
    pub fn probing(&self) -> bool {
        self.probing.is_some()
    }

    /// Only a saved choice of System default permits recording from the default input.
    pub fn input(&self) -> Option<&str> {
        self.saved.input.as_deref()
    }

    /// The same check applies to Record and to a restart after a stall.
    pub(crate) fn ready_recorder(&self) -> Result<recording::Tool, &'static str> {
        if self.probing() {
            return Err("Looking for a recorder.");
        }
        let tool = self.tool().ok_or("No recorder found. See Settings.")?;
        if self.input_missing() {
            return Err("The input chosen in Settings is unavailable.");
        }
        Ok(tool)
    }

    fn available_inputs(&self) -> &[recording::Input] {
        self.probe
            .as_ref()
            .filter(|probe| probe.tool.is_some_and(recording::Tool::can_choose_input))
            .map_or(&[], |probe| probe.inputs.as_slice())
    }

    /// Use the device the saved settings will record, even with an unsaved Settings draft.
    pub fn recording_input_label(&self) -> &str {
        let Some(name) = self.input() else {
            return "System default";
        };
        self.probe
            .as_ref()
            .and_then(|probe| probe.inputs.iter().find(|input| input.name == name))
            .map_or(name, |input| input.description.as_str())
    }

    /// The chosen input is gone. Recording stops here, not on another microphone.
    pub fn input_missing(&self) -> bool {
        self.missing_input(self.input())
    }

    fn missing_input(&self, chosen: Option<&str>) -> bool {
        chosen.is_some_and(|name| {
            !self
                .available_inputs()
                .iter()
                .any(|input| input.name == name)
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_no_recorder(&mut self) {
        self.recorder_offline = true;
        self.probing = None;
        self.probe = Some(Probe {
            tool: None,
            inputs: Vec::new(),
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_recorder_plugged_in(&mut self) {
        self.recorder_offline = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_failed_key_save(&mut self, slot: KeySlot) {
        let owner = self.draft.key_service(slot).expect("service with a key");
        let prior = self.key(slot).find(&owner).and_then(KeyState::stamp);
        let key = ProcessingKey::new(owner, "failed-key-fixture");
        self.field(slot)
            .put(KeyState::Held(prior, key, "Locked.".into()));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_matching_microphones(&mut self) {
        let mut probe = recording::probe().recv().unwrap();
        for input in &mut probe.inputs {
            input.description = "USB microphone".into();
        }
        probe.label_inputs();
        self.probe = Some(probe);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_input(&mut self, name: &str) {
        self.saved.input = Some(name.to_owned());
        self.draft.input = Some(name.to_owned());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_prompt_conflict(&mut self, mine: &str, theirs: &str) {
        self.set_prompt(view::Prompt::Clean, mine);
        let edits = self.edits();
        self.saved.clean_prompt = theirs.to_owned();
        self.apply_edits(edits);
    }

    /// Both keys saved for the services chosen now, as after the DM saved them in Settings.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_keys(&mut self) {
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            if let Some(service) = self.saved.key_service(slot) {
                let key = ProcessingKey::new(service.clone(), "fixture");
                let stamp = self
                    .vault
                    .save(
                        &key,
                        self.key(slot).find(&service).and_then(KeyState::stamp),
                    )
                    .expect("fixture key");
                let field = self.field(slot);
                field.directory = Directory::Ready;
                field.put(KeyState::Saved(service, stamp));
            }
        }
        self.saved.speech_key_for = self.saved.speech_url.clone();
        self.saved.llm_key_for = self.saved.llm_url.clone();
        self.replace_draft(self.saved.clone());
    }

    /// A key for the service in use. A key saved or held for another service does not count,
    /// because it must never be sent to a different company.
    pub fn has_key(&self, slot: KeySlot) -> bool {
        self.saved
            .key_service(slot)
            .is_some_and(|service| self.key(slot).find(&service).is_some_and(KeyState::usable))
    }

    /// Unlike a settings edit, a key never goes into a recovery file.
    pub fn key_close_warning(&self) -> Option<String> {
        let fields = [&self.speech_key, &self.llm_key];
        if fields.iter().any(|field| field.writing()) {
            return Some("Closing now may interrupt saving or removing an API key.".into());
        }
        let mut keys = Vec::new();
        for (slot, purpose) in [
            (KeySlot::Speech, "Speech"),
            (KeySlot::Llm, "Transcript and summary"),
        ] {
            let field = self.key(slot);
            let mut add = |provider, address: &str| {
                let name = key_service_name(provider, address);
                let label = format!("{purpose} key ({name})");
                if !keys.contains(&label) {
                    keys.push(label);
                }
            };
            if field.pasted() {
                let (provider, address) = self.draft.service(slot);
                add(provider, address);
            }
            for key in field.services.iter().filter_map(KeyState::held) {
                add(key.service().provider, &key.service().address);
            }
        }
        (!keys.is_empty()).then(|| format!("{} will be lost on close.", keys.join(", ")))
    }

    /// The first setting the job needs and the key field to focus, if any.
    pub fn problem(&self, plan: super::AudioPlan) -> Option<SettingsLink> {
        if let Some(reason) = self.saved.problem(plan) {
            return Some(SettingsLink {
                words: reason,
                key: None,
            });
        }
        let codex = self.saved.provider == Provider::CodexCli;
        let slot = if plan.sends_audio()
            && !self.has_key(KeySlot::Speech)
            && !super::is_local(&self.saved.speech_url)
        {
            KeySlot::Speech
        } else if codex && !self.codex_found {
            return Some(SettingsLink { words: "The codex command was not found. Install Codex, or choose another transcript and summary service in Settings.".into(), key: None });
        } else if !codex && !self.has_key(KeySlot::Llm) && !super::is_local(&self.saved.llm_url) {
            KeySlot::Llm
        } else {
            return None;
        };
        let (provider, address) = self.saved.service(slot);
        let words = match key_service_name(provider, address) {
            "OpenAI" => "Save an OpenAI key in Settings".to_owned(),
            name => format!("Save a key for {name} in Settings"),
        };
        Some(SettingsLink {
            words,
            key: self.saved.key_service(slot),
        })
    }

    fn request_key(&self, slot: KeySlot) -> RequestKey {
        let Some(owner) = self.saved.key_service(slot) else {
            return RequestKey::None;
        };
        match self.key(slot).find(&owner) {
            Some(KeyState::Saved(_, stamp)) => RequestKey::Keyring(owner, *stamp),
            Some(KeyState::Held(_, key, _) | KeyState::Saving(_, key, _)) => {
                RequestKey::Held(key.clone())
            }
            _ => RequestKey::None,
        }
    }

    pub(crate) fn key_loader(
        &self,
        plan: super::AudioPlan,
    ) -> impl FnOnce(&mut super::Request) -> Result<(), String> + Send + 'static {
        let vault = self.vault.clone();
        let speech = if plan.sends_audio() {
            self.request_key(KeySlot::Speech)
        } else {
            RequestKey::None
        };
        let llm = self.request_key(KeySlot::Llm);
        move |request| {
            let read = |owner: &KeyService, stamp| vault.load_checked(owner, stamp);
            request.speech_key = speech.load(KeySlot::Speech, &request.config, read)?;
            request.llm_key = llm.load(KeySlot::Llm, &request.config, read)?;
            Ok(())
        }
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

    /// Write only over the bytes Splat read. Retry a merge only while every
    /// pasted key still belongs to the same input the DM saw at Save.
    fn write_settings(&mut self, action: FormWrite) -> Result<Config, ()> {
        let slots = [KeySlot::Speech, KeySlot::Llm];
        let inputs = slots.map(|slot| self.key(slot).pasted().then(|| self.key_input(slot)));
        for _ in 0..2 {
            if !action.applies(&self.file) {
                return Err(());
            }
            let mut config = self.draft.clone();
            if self.speech_key.pasted() {
                config.speech_key_for = config.speech_url.clone();
            }
            if self.llm_key.pasted() {
                config.llm_key_for = config.llm_url.clone();
            }
            match self.store.save(&config) {
                Ok(()) => {
                    self.save_error = None;
                    self.file = FileState::InStep;
                    return Ok(config);
                }
                Err(NotWritten::Outside) => {
                    self.save_error = None;
                    self.read_file();
                    let changed = inputs
                        .map(|input| input.is_some_and(|old| self.key_input(old.slot) != old));
                    let retry = match (changed[0], changed[1]) {
                        (false, false) if action == FormWrite::Save => continue,
                        (false, false) => break,
                        (true, false) => {
                            "The speech service changed outside Splat. Check the address and paste the speech key again."
                        }
                        (false, true) => {
                            "The transcript and summary service changed outside Splat. Check the address and paste the transcript and summary key again."
                        }
                        (true, true) => {
                            "Both services changed outside Splat. Check the addresses and paste both keys again."
                        }
                    };
                    self.save_error = Some(if self.pasted_keys() {
                        retry.to_owned()
                    } else {
                        format!("No keys changed. {retry}")
                    });
                    return Err(());
                }
                Err(NotWritten::Gone) => {
                    self.save_error = None;
                    self.store.baseline = None;
                    self.file = FileState::Gone;
                    return Err(());
                }
                Err(NotWritten::Failed(error)) => {
                    self.save_error = Some(error);
                    return Err(());
                }
            }
        }
        self.save_error = Some("The settings file changed again. Check it and try again.".into());
        Err(())
    }

    /// Only these edits can go into a local draft. Keys have a separate lifetime.
    pub fn settings_draft(&self) -> bool {
        self.draft != self.saved
    }

    /// Keep only edits to the settings form. The key fields, held keys, and raw settings
    /// file (which can include fields Splat does not recognise) never enter recovery.
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        if !self.started {
            return;
        }
        let (draft, draft_work) = drafts
            .claim::<(bool, Edits)>(&self.draft_editor, splat_content::recovery::Kind::RECORDING);
        if let Some((had_file, edits)) = draft_work {
            self.apply_edits(edits);
            if had_file
                && self.store.baseline.is_none()
                && !matches!(self.file, FileState::Failed(_))
            {
                self.file = FileState::Gone;
            }
        }
        let had_file = self.store.baseline.is_some() || self.file == FileState::Gone;
        draft.changes(drafts, self.settings_draft(), || (had_file, self.edits()));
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
        self.choices.clear();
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
            // Recovery cannot change the last address associated with a key submission.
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
            self.replace_draft(draft);
        }
        if !conflicts.is_empty() && self.file == FileState::InStep {
            self.file = FileState::Conflict(conflicts);
        }
    }

    /// Snapshot the conflicting fields only when the DM asks to read them.
    pub fn comparison(&self) -> Option<(String, [String; 2])> {
        let FileState::Conflict(conflicts) = &self.file else {
            return None;
        };
        let draft = fields(&self.draft);
        if let [(field, file)] = conflicts.as_slice() {
            return Some((
                field_words(field).to_owned(),
                [
                    value_words(&draft[field]).to_owned(),
                    value_words(file).to_owned(),
                ],
            ));
        }
        let mut sides = [String::new(), String::new()];
        for (field, file) in conflicts {
            for (side, value) in sides.iter_mut().zip([&draft[field], file]) {
                if !side.is_empty() {
                    side.push_str("\n\n");
                }
                side.push_str(field_words(field));
                side.push('\n');
                side.push_str(value_words(value));
            }
        }
        Some(("Recording settings".to_owned(), sides))
    }

    /// A choice in the footer about the settings file: each one is a move of `FileState`.
    fn file_choice(&mut self, press: view::Press) {
        match (&self.file, press) {
            (FileState::Unreadable | FileState::Failed(_), view::Press::ReadAgain) => {
                self.read_file();
            }
            (_, view::Press::Replace) => self.save_settings_now(FormWrite::Replace),
            (_, view::Press::MakeAgain) => self.save_settings_now(FormWrite::MakeAgain),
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
                        self.replace_draft(draft);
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
                let words = match conflicts.as_slice() {
                    [(field, file)] => {
                        let theirs = value_words(file);
                        let short: String = theirs
                            .chars()
                            .take(60)
                            .map(|c| if c.is_control() { ' ' } else { c })
                            .collect();
                        let more = if theirs.chars().nth(60).is_some() {
                            "…"
                        } else {
                            ""
                        };
                        format!(
                            "{} in the file: \u{201c}{short}{more}\u{201d}",
                            field_words(field)
                        )
                    }
                    _ => format!("{} settings differ", conflicts.len()),
                };
                messages.outcome(
                    FaultMessage::new(&SettingsFault::Conflict(&words))
                        .choice(Choice::new(
                            MessageChoice::Choice("Compare changes"),
                            view::Press::Compare,
                        ))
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
        if self.recording_now && self.tool().is_some_and(recording::Tool::can_choose_input) {
            messages.outcome(Notice::new(crate::sentence!(
                "A new input applies to the next recording. Stop and record again to use it."
            )));
        }
        if self.pasted_keys() && (self.save_error.is_some() || self.file_wait().is_some()) {
            messages.outcome(Notice::new(crate::sentence!(
                "No keys changed. Any keys still in the form can be saved again."
            )));
        }
        if self.just_saved {
            let mut result = crate::sentence!("Settings saved.");
            let mut report = false;
            for (field, name) in [
                (&self.speech_key, "Speech"),
                (&self.llm_key, "Transcript and summary"),
            ] {
                if let Some(state) = field.submitted.as_ref().and_then(|owner| field.find(owner)) {
                    let outcome = match state {
                        KeyState::Saving(..) => {
                            report = true;
                            crate::sentence!("Saving the {} key.", name)
                        }
                        KeyState::Held(..) => {
                            report = true;
                            crate::sentence!(
                                "{} key not saved. Splat keeps it until it closes.",
                                name
                            )
                        }
                        KeyState::Saved(..) => crate::sentence!("{} key saved.", name),
                        _ => continue,
                    };
                    result = result.then(outcome);
                }
            }
            if report {
                messages.outcome(Notice::new(result));
            }
        }
        let changed_service = [KeySlot::Speech, KeySlot::Llm]
            .into_iter()
            .any(|slot| self.draft.service(slot) != self.saved.service(slot));
        if changed_service {
            messages.outcome(Notice::new(crate::sentence!(
                "Select Save settings to switch services."
            )));
        } else if let Some(link) = self.problem(super::AudioPlan::All) {
            let slot = link.slot();
            let problem = link.words();
            let problem = match slot {
                Some(KeySlot::Speech) => problem.replace(" in Settings", " under Speech service"),
                Some(KeySlot::Llm) => {
                    problem.replace(" in Settings", " under Transcript and summary")
                }
                None => problem.replace(" in Settings", ""),
            };
            let reason = problem.trim_end_matches('.');
            messages.outcome(Notice::new(if slot == Some(KeySlot::Speech) {
                crate::sentence!("{} to transcribe audio.", reason)
            } else {
                crate::sentence!("{}.", reason)
            }));
        }
        messages
    }
}

#[path = "settings/view.rs"]
pub mod view;

/// Leave URL credentials, query strings and fragments out of service labels.
fn display_address(address: &str) -> &str {
    address
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default()
}

/// Only a preset with the same API and base address can use its short name.
/// A custom service may share a host with a preset or another service.
fn key_service_name(provider: Provider, address: &str) -> &str {
    let address = address.trim().trim_end_matches('/');
    if address.is_empty() {
        return "this service";
    }
    SPEECH_CHOICES
        .iter()
        .chain(&LLM_CHOICES)
        .find(|(_, kind, url, _)| *kind == provider && *url == address)
        .map_or_else(|| display_address(address), |(name, ..)| name)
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
        let owner = Config {
            provider: Provider::Anthropic,
            llm_url: ANTHROPIC_URL.into(),
            ..Config::default()
        }
        .key_service(KeySlot::Llm)
        .unwrap();
        let held = ProcessingKey::new(owner, "private-key-in-use");
        settings
            .llm_key
            .put(KeyState::Held(None, held, "locked".into()));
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
        settings.simulate_keys();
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
        settings.set_key_typing(KeySlot::Speech, "replacement");
        press(&mut settings, view::Press::Replace);
        assert!(
            settings.take_replacement().is_some(),
            "Cancel the replacement"
        );
        settings.set_key_typing(KeySlot::Speech, "");
        settings.save_settings();
        assert_eq!(fs::read(&path).unwrap(), b"{ not settings");
        assert_eq!(settings.file, FileState::Unreadable);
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
        settings.set_key_typing(KeySlot::Speech, "replacement");
        press(&mut settings, view::Press::MakeAgain);
        assert!(settings.take_replacement().is_some());
        assert_eq!(settings.file, FileState::Gone);
        assert!(!path.exists());
        press(&mut settings, view::Press::MakeAgain);
        let approval = settings.take_replacement().unwrap();
        settings.confirm_replacement(&approval);
        finish(&mut settings, KeySlot::Speech);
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

    fn key_in_use(settings: &ProcessingSettings, slot: KeySlot) -> Option<Zeroizing<String>> {
        settings
            .request_key(slot)
            .load(slot, settings.in_use(), |_, _| {
                panic!("unexpected fallback to the keyring")
            })
            .unwrap()
    }

    /// Drive the same replies as the app, using only the fixture's own keyring.
    fn finish(settings: &mut ProcessingSettings, slot: KeySlot) {
        let field = settings.field(slot);
        let started = std::time::Instant::now();
        while field.writing() || matches!(field.directory, Directory::Checking(_)) {
            field.poll();
            assert!(started.elapsed().as_secs() < 5, "keyring reply");
            std::thread::yield_now();
        }
    }

    /// A key goes only to the service it was saved for. A Save that cannot write the
    /// settings file changes nothing: the key in use stays, and the typed key waits for a retry.
    #[test]
    fn a_refused_save_key_keeps_the_key_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-processing.json");
        let mut settings = ProcessingSettings::in_file(path.clone());
        let (first, _, first_url, _) = SPEECH_CHOICES[0];
        settings.choose_service(KeySlot::Speech, first);
        settings.save_settings();
        settings.set_key_typing(KeySlot::Speech, "key-of-a");
        settings
            .vault
            .reject(settings.draft.key_service(KeySlot::Speech).as_ref());
        settings.save_settings();
        assert_eq!(
            key_in_use(&settings, KeySlot::Speech)
                .as_deref()
                .map(String::as_str),
            Some("key-of-a")
        );
        finish(&mut settings, KeySlot::Speech);
        settings.vault.reject(None);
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
        settings.save_settings();
        assert!(footer(&settings).contains("No keys changed"));
        assert!(
            settings.save_error.is_some(),
            "the file write was attempted"
        );
        assert_eq!(
            key_in_use(&settings, KeySlot::Speech)
                .as_deref()
                .map(String::as_str),
            Some("key-of-a"),
            "the key in use is still A's, for A's service"
        );
        assert_eq!(settings.key_view(KeySlot::Speech).typing, "key-of-b");
        assert_eq!(settings.in_use().speech_key_for, first_url);
        settings.discard_settings();
        assert!(
            settings.key_view(KeySlot::Speech).typing.is_empty(),
            "Discard clears the pasted key"
        );
        let retry = settings
            .key_view(KeySlot::Speech)
            .retry
            .expect("retry the held key");
        settings.retry_key(&retry);
        assert_eq!(
            key_in_use(&settings, KeySlot::Speech).unwrap().as_str(),
            "key-of-a"
        );
        finish(&mut settings, KeySlot::Speech);
        assert!(settings.key_view(KeySlot::Speech).saved);
        // A locked keyring at startup must not require a restart or a new key.
        settings.speech_key.services.clear();
        settings.speech_key.directory = Directory::Unavailable("Locked.".into());
        settings.set_key_typing(KeySlot::Speech, "replacement");
        let retry = settings
            .key_view(KeySlot::Speech)
            .retry
            .expect("recheck the keyring");
        assert_eq!(retry.label(), "Try again");
        settings.retry_key(&retry);
        assert!(matches!(
            settings.speech_key.directory,
            Directory::Checking(_)
        ));
        assert!(!settings.settings_state().can_save());
        finish(&mut settings, KeySlot::Speech);
        assert!(settings.key_view(KeySlot::Speech).saved);
        assert_eq!(settings.key_view(KeySlot::Speech).typing, "replacement");
        // Codex hides the text key field. Saved services can still check the
        // text keys again without changing the selected provider.
        assert!(settings.uses_codex());
        let text = Config {
            provider: Provider::Anthropic,
            llm_url: ANTHROPIC_URL.to_owned(),
            ..Config::default()
        }
        .key_service(KeySlot::Llm)
        .unwrap();
        settings
            .vault
            .save(&ProcessingKey::new(text, "text"), None)
            .unwrap();
        settings.llm_key.directory = Directory::Unavailable("Locked.".into());
        assert!(matches!(
            settings.service_check(KeySlot::Llm),
            view::ServiceCheck::Unavailable(_)
        ));
        settings.retry_key(&view::KeyRetry::Directory(KeySlot::Llm));
        assert!(matches!(
            settings.service_check(KeySlot::Llm),
            view::ServiceCheck::Busy(_)
        ));
        finish(&mut settings, KeySlot::Llm);
        assert!(matches!(
            settings.service_check(KeySlot::Llm),
            view::ServiceCheck::Ready
        ));
        assert_eq!(settings.saved_services().len(), 2);
        assert!(settings.uses_codex());
    }

    #[test]
    fn a_saved_microphone_needs_a_recorder_that_can_use_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = ProcessingSettings::in_file(dir.path().join("session-processing.json"));
        settings.set_input(Some("table.mic".into()));
        settings.save_settings();
        // The system can list microphones even if the installed recorder cannot select one.
        let mut probe = recording::probe().recv().unwrap();
        probe.tool = Some(recording::Tool::Arecord);
        settings.probe = Some(probe);
        assert!(
            settings.ready_recorder().is_err() && settings.sound_lock().is_some(),
            "a named input cannot silently fall back to the default"
        );
        let view::Recorder::Found { inputs, .. } = settings.recorder() else {
            panic!("the recorder is installed");
        };
        assert_eq!(
            inputs,
            Some(vec![
                (None, "System default".into()),
                (Some("table.mic".into()), "table.mic (unavailable)".into()),
            ]),
            "offer the default without listing unsupported devices"
        );
        settings.set_input(None);
        assert!(
            settings.ready_recorder().is_err() && settings.sound_lock().is_none(),
            "only Check input uses the unsaved default"
        );
        settings.save_settings();
        assert_eq!(
            settings.ready_recorder(),
            Ok(recording::Tool::Arecord),
            "saving the default makes recording available"
        );
    }

    #[test]
    fn a_replacement_input_keeps_its_identity_and_sound_check_across_refresh() {
        let ctx = StateContext::new();
        let dir = tempfile::tempdir().unwrap();
        let mut settings = ProcessingSettings::in_file(dir.path().join("session-processing.json"));
        settings.simulate_input("table.mic");
        let mut probe = recording::probe().recv().unwrap();
        probe.inputs[1].description = "Table microphone".into();
        for _ in 0..2 {
            let (tx, rx) = mpsc::channel();
            settings.probing = Some(rx);
            tx.send(probe.clone()).unwrap();
            settings.poll(&ctx);
            let view::Recorder::Found {
                inputs: Some(choices),
                ..
            } = settings.recorder()
            else {
                panic!("missing device choices");
            };
            let labels = choices
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(
                labels[&Some("desk.mic".into())],
                "desk.mic · Table microphone",
                "the other input has its own label"
            );
            assert_eq!(
                settings.recording_input_label(),
                "table.mic · Table microphone",
                "consent follows the saved key"
            );
            probe.inputs.reverse();
        }
        settings.simulate_input("unplugged");
        settings.set_input(Some("table.mic".into()));
        let (tx, rx) = mpsc::channel();
        settings.sound = Some(SoundCheck::Listening(rx));
        let refresh = |settings: &mut ProcessingSettings| {
            settings.probed = Some(std::time::Instant::now() - std::time::Duration::from_secs(6));
            settings.poll(&ctx);
        };
        refresh(&mut settings);
        let _ = tx.send(Some(true));
        settings.poll(&ctx);
        assert_eq!(
            settings.sound_status(),
            Some("Heard sound."),
            "a delayed check survives the automatic search"
        );
        refresh(&mut settings);
        assert_eq!(
            settings.sound_status(),
            Some("Heard sound."),
            "a completed check survives the next search"
        );
        let (tx, rx) = mpsc::channel();
        settings.sound = Some(SoundCheck::Listening(rx));
        settings.set_input(Some("desk.mic".into()));
        let _ = tx.send(Some(true));
        settings.poll(&ctx);
        assert_eq!(
            settings.sound_status(),
            None,
            "a late reply belongs only to the tested input"
        );
    }

    #[test]
    fn a_complete_transcript_skips_the_speech_key() {
        use crate::processing::{AudioPlan, Request};
        let dir = tempfile::tempdir().unwrap();
        let mut settings = ProcessingSettings::in_file(dir.path().join("session-processing.json"));
        settings.codex_found = true;
        assert_eq!(
            settings.problem(AudioPlan::All).unwrap().slot(),
            Some(KeySlot::Speech)
        );
        assert_eq!(settings.problem(AudioPlan::TranscriptOnly), None);
        assert!(footer(&settings).contains("to transcribe audio"));
        settings.choose_service(KeySlot::Llm, "Anthropic");
        settings.save_settings();
        assert_eq!(
            settings.problem(AudioPlan::TranscriptOnly).unwrap().slot(),
            Some(KeySlot::Llm)
        );
        settings.simulate_keys();
        let mut request = Request {
            recording: Default::default(),
            config: settings.in_use().clone(),
            context: String::new(),
            speech_hint: String::new(),
            speech_key: None,
            llm_key: None,
            codex_program: Default::default(),
            replace: None,
        };
        for plan in [AudioPlan::All, AudioPlan::TranscriptOnly] {
            settings.key_loader(plan)(&mut request).unwrap();
            assert_eq!(request.speech_key.is_some(), plan == AudioPlan::All);
            assert!(request.llm_key.is_some());
        }
    }

    #[test]
    fn pasted_keys_belong_to_the_service_shown_when_pasted() {
        use KeySlot::{Llm, Speech};
        let mut settings = ProcessingSettings::default();
        assert!(footer(&settings).contains("Save an OpenAI key"));
        let link = settings.problem(crate::processing::AudioPlan::All).unwrap();
        settings.choose_service(Speech, "Groq");
        let groq_input = settings.key_view(Speech).input;
        settings.focus_recording(RecordingDestination::Processing(link.clone()));
        settings.focus_recording(RecordingDestination::Input);
        assert!(settings.key_mismatch(Speech).is_none());
        settings.focus_recording(RecordingDestination::Processing(link));
        assert!(!settings.take_focus_input());
        settings.edit_key(groq_input, "late edit");
        assert!(
            settings.key_view(Speech).typing.is_empty(),
            "the repair hid the Groq editor"
        );
        assert!(!settings.take_focus_key(Speech));
        assert!(settings.key_mismatch(Speech).unwrap().contains("OpenAI"));
        let advice = footer(&settings);
        assert!(
            advice.contains("Save settings") && !advice.contains("OpenAI"),
            "{advice}"
        );
        settings.discard_settings();
        assert!(settings.take_focus_key(Speech));
        assert!(!settings.take_focus_key(Speech));
        assert!(footer(&settings).contains("Save an OpenAI key"));
        settings.choose_service(Llm, "Anthropic");
        settings.set_key_typing(Llm, "text");
        settings.set_key_typing(Speech, "speech");
        let old_input = settings.key_view(Speech).input;
        settings.set_setting(view::Setting::SpeechModel, "other model");
        assert_eq!(settings.key_view(Speech).typing, "speech");
        let address =
            view::ServiceEdit::Field(view::Setting::SpeechUrl, "https://speech.example".into());
        let stale = settings
            .edit_service(address.clone())
            .expect("ask about the paste");
        settings.set_key_typing(Speech, "replacement");
        settings.confirm_service(stale);
        assert_eq!(
            settings.key_view(Speech).typing,
            "replacement",
            "a stale confirmation cannot drop a later paste"
        );
        let current = settings
            .edit_service(address)
            .expect("ask about the new paste");
        settings.confirm_service(current);
        assert!(
            settings.key_view(Speech).typing.is_empty(),
            "the address changed"
        );
        settings.edit_key(old_input, "late edit");
        assert!(
            settings.key_view(Speech).typing.is_empty(),
            "ignore a replaced input"
        );
        assert_eq!(settings.key_view(Llm).typing, "text");
        settings.choose_service(Speech, "Groq");
        settings.set_setting(view::Setting::SpeechModel, "my Groq model");
        settings.choose_service(Speech, OTHER_SERVICE);
        assert_eq!(
            settings.setting(view::Setting::SpeechUrl),
            "https://speech.example"
        );
        assert_eq!(settings.setting(view::Setting::SpeechModel), "other model");
        assert!(settings.key_view(Speech).typing.is_empty());
        settings.choose_service(Speech, "Groq");
        assert_eq!(
            settings.setting(view::Setting::SpeechModel),
            "my Groq model"
        );
        settings.choose_service(Llm, "OpenAI");
        assert!(
            settings.key_view(Llm).typing.is_empty(),
            "the provider changed"
        );
        settings.set_key_typing(Llm, "replacement");
        settings.choose_service(Llm, LLM_CHOICES[0].0);
        settings.choose_service(Llm, "OpenAI");
        assert!(
            settings.key_view(Llm).typing.is_empty(),
            "Codex hid the field"
        );
    }

    #[test]
    fn each_key_keeps_its_owner_through_failure_quit_and_removal() {
        for (slot, other) in [(KeySlot::Speech, "Groq"), (KeySlot::Llm, "Anthropic")] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("session-processing.json");
            let mut settings = ProcessingSettings::in_file(path.clone());
            settings.choose_service(slot, "OpenAI");
            settings.save_settings();
            let first = settings.in_use().key_service(slot).unwrap();
            let old = ProcessingKey::new(first.clone(), "previous");
            let (found, rx) = mpsc::channel();
            let stamp = settings.vault.save(&old, None).unwrap();
            settings.field(slot).directory = Directory::Checking(rx);
            settings.choose_service(slot, other);
            settings.save_settings();
            settings.set_key_typing(slot, "replacement");
            settings.save_settings();
            assert!(
                !settings.settings_state().can_save(),
                "a late read cannot race a replacement"
            );
            found
                .send(Ok(Listing::Services(vec![(first.clone(), stamp)])))
                .unwrap();
            finish(&mut settings, slot);
            settings
                .vault
                .reject(settings.draft.key_service(slot).as_ref());
            settings.save_settings();
            let saving = settings.key_view(slot);
            assert!(!saving.saved && saving.pending.is_some() && saving.remove.is_none());
            assert!(settings.key_close_warning().is_some());
            let busy = settings
                .saved_services()
                .into_iter()
                .find(|row| row.label.contains("OpenAI"))
                .unwrap();
            settings.confirm_removal(&busy);
            settings.set_key_typing(slot, "next");
            settings.save_settings();
            assert_eq!(
                settings.key_view(slot).typing,
                "next",
                "one operation at a time"
            );
            finish(&mut settings, slot);
            let failed = settings.key_view(slot);
            assert!(!failed.saved && failed.held && failed.pending.is_none());
            assert!(failed.not_kept.unwrap().contains("until it closes"));
            assert_eq!(key_in_use(&settings, slot).unwrap().as_str(), "replacement");
            settings.set_key_typing(slot, "");
            assert!(
                settings.key_close_warning().is_some(),
                "a failed save leaves the only copy of the replacement in memory"
            );
            settings.vault.reject(None);
            let vault = settings.vault.clone();
            drop(settings);

            // A quit before the write finishes has the same two persisted values:
            // the new address in the settings file and the old entry in the keyring.
            let mut settings = ProcessingSettings::in_file(path);
            settings.vault = vault;
            settings.check_keys(slot);
            finish(&mut settings, slot);
            assert!(
                !settings.has_key(slot),
                "the file cannot relabel the old key"
            );
            assert!(key_in_use(&settings, slot).is_none());
            let warning = settings.key_view(slot).for_another.unwrap();
            assert!(warning.contains("OpenAI") && warning.contains(other));
            settings.set_key_typing(slot, "new");
            settings.save_settings();
            finish(&mut settings, slot);
            assert!(settings.has_key(slot));
            let read = |entry| {
                settings
                    .request_key(slot)
                    .load(slot, settings.in_use(), |_, _| Ok(entry))
            };
            assert!(
                read(old).is_err(),
                "a stale worker must validate the entry it actually reads"
            );
            let current = ProcessingKey::new(settings.in_use().key_service(slot).unwrap(), "new");
            assert_eq!(read(current).unwrap().unwrap().as_str(), "new");
            let queued = settings.request_key(slot);
            let previous = settings.key_view(slot).remove.unwrap();
            settings.set_key_typing(slot, "another key for the same service");
            settings.save_settings();
            let stale = settings
                .take_replacement()
                .expect("replace needs a decision");
            settings.set_key_typing(slot, "edited replacement");
            settings.confirm_replacement(&stale);
            assert_eq!(settings.key_view(slot).typing, "edited replacement");
            settings.save_settings();
            let approval = settings.take_replacement().unwrap();
            settings.confirm_replacement(&approval);
            finish(&mut settings, slot);
            let read = |owner: &KeyService, stamp| settings.vault.load_checked(owner, stamp);
            assert!(
                queued.load(slot, settings.in_use(), read).is_err(),
                "a queued request cannot use a replacement key for the same service"
            );
            assert_eq!(
                settings
                    .request_key(slot)
                    .load(slot, settings.in_use(), read)
                    .unwrap()
                    .unwrap()
                    .as_str(),
                "edited replacement"
            );
            settings.confirm_removal(&previous);
            assert!(
                settings.has_key(slot),
                "an old confirmation cannot delete a replacement"
            );
            let current = settings.key_view(slot).remove.unwrap();
            settings
                .vault
                .reject(settings.draft.key_service(slot).as_ref());
            settings.confirm_removal(&current);
            assert!(settings.key_view(slot).pending.is_some());
            assert!(key_in_use(&settings, slot).is_none());
            finish(&mut settings, slot);
            let failed = settings.key_view(slot);
            assert!(!failed.saved && !failed.held && failed.remove.is_some());
            assert_eq!(
                failed.not_kept.as_deref(),
                Some(
                    "Could not remove the key. The key may still be saved. Try removing it again."
                )
            );
            assert!(key_in_use(&settings, slot).is_none());
            settings.vault.reject(None);
            settings.confirm_removal(&failed.remove.unwrap());
            finish(&mut settings, slot);
            assert!(settings.key_view(slot).remove.is_none());
            assert!(settings.key_close_warning().is_none());
            settings.choose_service(slot, "OpenAI");
            settings.save_settings();
            assert!(
                settings.has_key(slot),
                "a different service's original key remains"
            );
            assert_eq!(settings.saved_services().len(), 1);
        }
    }

    #[test]
    fn one_save_reports_each_key_and_never_puts_keys_in_drafts_or_undo() {
        use KeySlot::{Llm, Speech};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-processing.json");
        let mut settings = ProcessingSettings::in_file(path.clone());
        let mut drafts = splat_content::recovery::Drafts::new(None);
        settings.set_key_typing(Speech, "private-speech");
        assert!(
            settings.settings_state().can_save(),
            "a key alone enables Save"
        );
        settings.recover(&mut drafts);
        assert!(drafts.is_empty());
        settings.choose_service(Llm, "Anthropic");
        settings.set_key_typing(Llm, "private-text");
        settings
            .vault
            .reject(settings.draft.key_service(Llm).as_ref());
        settings.save_settings();
        finish(&mut settings, Llm);
        finish(&mut settings, Speech);
        assert_eq!(settings.saved.provider, Provider::Anthropic);
        assert!(settings.key_view(Speech).saved);
        assert!(settings.key_view(Llm).held);
        let outcome = footer(&settings);
        for part in [
            "Settings saved.",
            "Speech key saved.",
            "Transcript and summary key not saved.",
        ] {
            assert!(outcome.contains(part), "{outcome}");
        }
        assert!(!outcome.contains("private-"));
        assert!(!fs::read_to_string(&path).unwrap().contains("private-"));
        assert_eq!(
            settings.settings_state().word(),
            crate::design::save_row::SaveWord::NotSaved
        );
        let retry = settings.key_view(Llm).retry.unwrap();
        settings.choose_service(Llm, "OpenAI");
        settings.retry_key(&retry);
        assert!(
            !settings.key(Llm).writing(),
            "the old field no longer owns Retry"
        );
        let warning = settings.key_close_warning().unwrap();
        assert!(warning.contains("Transcript and summary key (Anthropic)"));
        assert!(!warning.contains("private-text"));
        let failed = settings
            .other_keys()
            .pop()
            .expect("the inactive Anthropic key");
        assert!(failed.temporary);
        settings.vault.reject(None);
        settings.retry_key(&view::KeyRetry::Save(failed));
        finish(&mut settings, Llm);
        assert!(settings.key_close_warning().is_none());
        assert!(!settings.key_view(Llm).saved);
        settings.choose_service(Llm, "Anthropic");
        assert!(settings.key_view(Llm).saved);

        // A replacement fails after confirmation. Forget only its temporary copy.
        let owner = settings.saved.key_service(Speech).unwrap();
        settings.vault.reject(Some(&owner));
        settings.set_key_typing(Speech, "private-new");
        settings.save_settings();
        let approval = settings.take_replacement().unwrap();
        settings.confirm_replacement(&approval);
        finish(&mut settings, Speech);
        assert_eq!(
            key_in_use(&settings, Speech).unwrap().as_str(),
            "private-new"
        );
        settings.set_key_typing(Speech, "private-other");
        settings.discard_settings();
        assert_eq!(
            key_in_use(&settings, Speech).unwrap().as_str(),
            "private-new"
        );
        let temporary = settings.key_view(Speech).remove.unwrap();
        settings.confirm_removal(&temporary);
        assert!(settings.key_view(Speech).saved);
        let restored = settings
            .request_key(Speech)
            .load(Speech, settings.in_use(), |id, stamp| {
                settings.vault.load_checked(id, stamp)
            })
            .unwrap()
            .unwrap();
        assert_eq!(restored.as_str(), "private-speech");
        assert!(settings.has_key(Llm));
    }

    #[test]
    fn a_key_save_cannot_follow_an_outside_change_of_service() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-processing.json");
        let mut settings = ProcessingSettings::in_file(path.clone());
        settings.set_key_typing(KeySlot::Speech, "pasted");
        let other = Config {
            speech_url: SPEECH_CHOICES[1].2.into(),
            ..Config::default()
        };
        fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
        settings.save_settings();
        assert_eq!(
            settings.in_use(),
            &other,
            "Save stopped when the service changed"
        );
        assert!(settings.key_view(KeySlot::Speech).typing.is_empty());
        assert!(!settings.key_view(KeySlot::Speech).held);
        let notice = footer(&settings);
        assert!(
            notice.contains("No keys changed.") && notice.contains("paste the speech key again"),
            "{notice}"
        );

        // A file repaired while the key dialog is open keeps the new bytes.
        settings.simulate_keys();
        settings.set_setting(view::Setting::SpeechModel, "whisper");
        fs::write(&path, b"{ broken").unwrap();
        settings.save_settings();
        settings.set_key_typing(KeySlot::Speech, "replacement");
        press(&mut settings, view::Press::Replace);
        let approval = settings.take_replacement().unwrap();
        let repaired = serde_json::to_vec(&other).unwrap();
        fs::write(&path, &repaired).unwrap();
        settings.confirm_replacement(&approval);
        assert_eq!(fs::read(&path).unwrap(), repaired);
        assert_eq!(settings.key_view(KeySlot::Speech).typing, "replacement");
        assert!(settings.key_view(KeySlot::Speech).saved);
    }
}
