//! Settings for recording and processing: which input, which speech service, which LLM. The
//! choices live in a small file beside the settings file. Keys live in the keyring.
use super::{
    ANTHROPIC_MODEL, ANTHROPIC_URL, AudioPlan, CODEX_MODEL, Config, KeyService,
    OPENAI_SPEECH_MODEL, OPENAI_URL, Provider, Request, default_clean_prompt,
    default_review_prompt,
};
use crate::{
    credentials::{KeySlot, Keyring, Secret},
    design::{Acts, Save, Tone},
    recording::{self, Probe},
    state_context::{StateContext, Waker},
};
use serde_json::{Map, Value};
use splat_campaign::file_batch::{self, Written};
use splat_content::recovery;
use std::{collections::BTreeMap, fs, path::PathBuf, sync::mpsc, time::Duration, time::Instant};
use zeroize::Zeroizing;

/// Common services, to fill the address: the name, the API, the address and the model.
type Preset = (&'static str, Provider, &'static str, &'static str);
const COMPATIBLE: Provider = Provider::OpenAiCompatible;
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const LLM_CHOICES: [Preset; 7] = [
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
    ("OpenAI", COMPATIBLE, OPENAI_URL, ""),
    ("Google Gemini", COMPATIBLE, GEMINI_URL, ""),
    ("OpenRouter", COMPATIBLE, "https://openrouter.ai/api/v1", ""),
    (
        "Ollama on this computer",
        COMPATIBLE,
        "http://localhost:11434/v1",
        "",
    ),
    OTHER_SERVICE,
];
const SPEECH_CHOICES: [Preset; 4] = [
    ("OpenAI", COMPATIBLE, OPENAI_URL, OPENAI_SPEECH_MODEL),
    ("Groq", COMPATIBLE, "https://api.groq.com/openai/v1", ""),
    (
        "whisper.cpp on this computer",
        COMPATIBLE,
        "http://localhost:8080/v1",
        "",
    ),
    OTHER_SERVICE,
];
const OTHER_SERVICE: Preset = ("Another service", COMPATIBLE, "", "");
const SLOTS: [KeySlot; 2] = [KeySlot::Speech, KeySlot::Llm];

fn presets(slot: KeySlot) -> &'static [Preset] {
    match slot {
        KeySlot::Speech => &SPEECH_CHOICES,
        KeySlot::Llm => &LLM_CHOICES,
    }
}

/// One row of a task's service menu. The last row is a service of the DM's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ServiceChoice {
    slot: KeySlot,
    at: usize,
}

impl ServiceChoice {
    pub fn menu(slot: KeySlot) -> impl Iterator<Item = (Self, &'static str)> {
        (0..presets(slot).len()).map(move |at| (Self { slot, at }, presets(slot)[at].0))
    }

    pub fn name(self) -> &'static str {
        presets(self.slot)[self.at].0
    }

    pub fn custom(self) -> bool {
        self.at + 1 == presets(self.slot).len()
    }
}

/// An address without credentials, a query or a fragment.
fn shown_address(address: &str) -> &str {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    address.rsplit('@').next().unwrap_or_default()
}

/// A service's short name, else its address.
fn service_name(provider: Provider, address: &str) -> &str {
    let address = address.trim().trim_end_matches('/');
    if address.is_empty() {
        return "this service";
    }
    let mut known = SPEECH_CHOICES.iter().chain(&LLM_CHOICES);
    known
        .find(|(_, kind, url, _)| *kind == provider && *url == address)
        .map_or_else(|| shown_address(address), |(name, ..)| name)
}

fn task(slot: KeySlot) -> &'static str {
    match slot {
        KeySlot::Speech => "speech",
        KeySlot::Llm => "transcript and summary",
    }
}

fn capital(words: &str) -> String {
    let (first, rest) = words.split_at(1);
    first.to_uppercase() + rest
}

/// A text of the form that a service needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    SpeechUrl,
    SpeechModel,
    LlmUrl,
    LlmModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Clean,
    Review,
}

impl Prompt {
    /// The field in the settings file, the object in words, and Splat's own instructions.
    fn parts(self) -> (&'static str, &'static str, fn() -> String) {
        match self {
            Self::Clean => ("clean_prompt", "first pass", default_clean_prompt),
            Self::Review => ("review_prompt", "second pass", default_review_prompt),
        }
    }
}

/// The settings file against what Splat last read or wrote. A repair is the DM's choice only.
#[derive(Clone, Debug, Default, PartialEq)]
enum FileState {
    #[default]
    InStep,
    /// It does not read or parse, and why.
    Unreadable(String),
    /// The file that Splat read or wrote is gone.
    Gone,
    /// The fields that the DM and an outside edit both changed, with the file's values.
    Conflict(Vec<(String, Value)>),
}

/// The DM's choice about the settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    ReadAgain,
    Replace,
    MakeAgain,
    Compare,
    KeepMine,
    UseFile,
}

/// A line under the form: its tone, its words, and the choices it offers.
pub type Note = (Tone, String, &'static [(&'static str, Press)]);

/// One edited field. A conflict still needs a choice after a restart, even if the file did not
/// change again.
#[derive(serde::Serialize, serde::Deserialize)]
struct Edit {
    before: Value,
    mine: Value,
    conflict: bool,
}

type Edits = BTreeMap<String, Edit>;

fn fields(config: &Config) -> Map<String, Value> {
    match serde_json::to_value(config) {
        Ok(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

fn value_words(value: &Value) -> &str {
    value.as_str().unwrap_or("nothing")
}

fn field_words(field: &str) -> &str {
    match field {
        "input" => "Input",
        "speech_url" => "Speech address",
        "speech_model" => "Speech model",
        "provider" => "Transcript and summary service",
        "llm_url" => "Transcript and summary address",
        "llm_model" => "Transcript and summary model",
        "clean_prompt" => "First pass instructions",
        "review_prompt" => "Second pass instructions",
        other => other,
    }
}

type Reply<T> = mpsc::Receiver<Result<T, String>>;

/// The keyring can wait on a locked wallet, so no call runs on the UI thread.
fn in_background<T: Send + 'static>(
    wake: &Waker,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Reply<T> {
    let (tx, rx) = mpsc::channel();
    let wake = wake.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        wake.request_repaint();
    });
    rx
}

fn answer<T>(rx: &Reply<T>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(_) => Some(Err("The keyring stopped responding.".into())),
    }
}

/// The key of one service.
struct Key {
    service: KeyService,
    /// A key that the keyring does not hold yet. It goes when Splat closes.
    held: Option<Secret>,
    /// The keyring holds a key for the service, also under a held one.
    kept: bool,
    state: KeyState,
}

enum KeyState {
    Rest,
    Saving(Reply<()>),
    NotSaved(String),
    Removing(Reply<()>),
    NotRemoved(String),
}

impl Key {
    fn saved(service: KeyService) -> Self {
        Self {
            service,
            held: None,
            kept: true,
            state: KeyState::Rest,
        }
    }

    /// A key that is going, or that could not go, is never sent.
    fn usable(&self) -> bool {
        !matches!(self.state, KeyState::Removing(_) | KeyState::NotRemoved(_))
    }

    fn pending(&self) -> Option<&'static str> {
        match self.state {
            KeyState::Saving(_) => Some("Saving the key…"),
            KeyState::Removing(_) => Some("Removing the key…"),
            _ => None,
        }
    }

    fn fault(&self) -> Option<String> {
        match &self.state {
            KeyState::NotSaved(error) => Some(format!(
                "{error} Splat keeps this key until it closes. An older key may still be saved."
            )),
            KeyState::NotRemoved(error) => Some(format!(
                "{error} The key may still be saved. Try removing it again."
            )),
            _ => None,
        }
    }

    /// False when its removal is done.
    fn poll(&mut self) -> bool {
        match &self.state {
            KeyState::Saving(rx) => match answer(rx) {
                Some(Ok(())) => *self = Self::saved(self.service.clone()),
                Some(Err(error)) => self.state = KeyState::NotSaved(error),
                None => {}
            },
            KeyState::Removing(rx) => match answer(rx) {
                Some(Ok(())) => return false,
                Some(Err(error)) => self.state = KeyState::NotRemoved(error),
                None => {}
            },
            _ => {}
        }
        true
    }
}

#[derive(Default)]
enum Listing {
    #[default]
    Ready,
    Checking(Reply<Vec<KeyService>>),
    Failed(String),
}

/// The keys of one task.
#[derive(Default)]
struct Keys {
    /// The key in the field, for the service that the form shows.
    typing: Secret,
    /// The field starts anew with each service, so that its history holds no other key.
    revision: u64,
    listing: Listing,
    all: Vec<Key>,
}

impl Keys {
    fn clear(&mut self) {
        self.typing = Secret::default();
        self.revision += 1;
    }

    fn pasted(&self) -> bool {
        !self.typing.trim().is_empty()
    }

    fn busy(&self) -> bool {
        self.all.iter().any(|key| key.pending().is_some())
    }

    fn find(&self, service: &KeyService) -> Option<&Key> {
        self.all.iter().find(|key| key.service == *service)
    }

    fn poll(&mut self) {
        if let Listing::Checking(rx) = &self.listing
            && let Some(result) = answer(rx)
        {
            self.listing = match result {
                Ok(services) => {
                    self.all = services.into_iter().map(Key::saved).collect();
                    Listing::Ready
                }
                Err(error) => Listing::Failed(error),
            };
        }
        self.all.retain_mut(Key::poll);
    }
}

/// A key's row: what it is for, and what the DM can do with it.
#[derive(Clone)]
pub struct KeyRow {
    service: KeyService,
    /// `Speech key (OpenAI)`.
    pub name: String,
    /// `Remove speech key (OpenAI)`.
    pub remove: String,
    pub detail: String,
    /// Only Splat holds it: the keyring did not take it.
    pub temporary: bool,
    pub pending: Option<&'static str>,
    pub error: Option<String>,
}

/// The key field of the service that the form shows.
pub struct KeyView {
    pub typing: String,
    pub revision: u64,
    pub saved: bool,
    pub fits: bool,
    pub remove: Option<KeyRow>,
    pub retry: bool,
    pub pending: Option<&'static str>,
    /// The key saved for another service, in words.
    pub for_another: Option<String>,
    /// Why the keyring did not list, keep or remove the key.
    pub fault: Option<String>,
}

/// The saved keys that a Save would replace. Nothing is written before the DM agrees.
pub struct KeyReplacement {
    pub keys: Vec<KeyRow>,
    repair: bool,
}

pub enum ServiceEdit {
    Service(ServiceChoice),
    Text(Setting, String),
}

/// What a recording needs from Settings, and the saved service that needs a key.
#[derive(Clone, PartialEq, Eq)]
pub struct SettingsLink {
    words: String,
    key: Option<KeyService>,
}

impl SettingsLink {
    pub fn words(&self) -> &str {
        &self.words
    }
}

impl std::fmt::Debug for SettingsLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SettingsLink")
    }
}

pub enum RecordingDestination {
    Input,
    Processing(SettingsLink),
}

enum SoundCheck {
    Listening(mpsc::Receiver<Option<bool>>),
    Result(&'static str),
}

const FORM: &str = "form";

#[derive(Default)]
pub struct ProcessingSettings {
    started: bool,
    path: Option<PathBuf>,
    /// The file's bytes as Splat last read or wrote them. `None`: no file.
    seen: Option<Vec<u8>>,
    file: FileState,
    /// What recording and processing use.
    saved: Config,
    /// The form. `set_draft` is its one change, and `commit` its one write.
    draft: Config,
    recovery: recovery::Editor,
    just_saved: bool,
    save_error: Option<String>,
    /// Undo of Discard and of each instruction's Reset.
    pub acts: Acts<Self>,
    /// The form as each service left it, so that a second look finds its address and model.
    choices: Vec<(ServiceChoice, Config)>,
    focus: Option<RecordingDestination>,
    /// A recording is live, so a new input cannot apply to it.
    pub recording_now: bool,
    probe: Option<Probe>,
    probing: Option<mpsc::Receiver<Probe>>,
    probed: Option<Instant>,
    sound: Option<SoundCheck>,
    codex_found: bool,
    wake: Waker,
    vault: Keyring,
    keys: [Keys; 2],
    replacing: Option<KeyReplacement>,
    #[cfg(any(test, feature = "test-support"))]
    recorder_offline: bool,
}

impl ProcessingSettings {
    pub fn poll(&mut self, ctx: &StateContext) {
        if !self.started {
            self.started = true;
            self.wake = ctx.waker();
            let test = cfg!(any(test, feature = "test-support"));
            if !test {
                self.path = directories::ProjectDirs::from("", "", "splat")
                    .map(|dirs| dirs.config_dir().join("session-processing.json"));
            }
            self.read_file();
            self.probing = Some(recording::probe());
            self.codex_found = test || recording::on_path("codex");
            SLOTS.into_iter().for_each(|slot| self.check_keys(slot));
        }
        // The table waits while a chosen input is missing, so keep looking.
        let due = |at: Instant| at.elapsed() >= Duration::from_secs(5);
        if self.input_missing() && self.probed.is_none_or(due) {
            self.look_again();
        }
        if let Some(mut found) = self.probing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            found.label_inputs();
            let previous = self.tool();
            self.probe = Some(found);
            self.probing = None;
            if self.tool() != previous || self.missing(self.chosen_input()) {
                self.sound = None;
            }
        } else if self.probing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(SoundCheck::Listening(reply)) = &self.sound {
            let words = match reply.try_recv() {
                Err(mpsc::TryRecvError::Empty) => None,
                Ok(Some(true)) => Some("Heard sound."),
                Ok(Some(false)) => Some("No sound. Check the microphone and try again."),
                _ => Some("Could not check this input. Refresh and try again."),
            };
            if let Some(words) = words {
                self.sound = Some(SoundCheck::Result(words));
            }
        }
        self.keys.iter_mut().for_each(Keys::poll);
    }

    /// What recording and processing use, never the form.
    pub fn in_use(&self) -> &Config {
        &self.saved
    }
}

/// The recorder and its input.
impl ProcessingSettings {
    pub fn look_again(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        if self.recorder_offline {
            return;
        }
        if self.probing.is_none() {
            self.probing = Some(recording::probe());
            self.probed = Some(Instant::now());
        }
    }

    pub fn probing(&self) -> bool {
        self.probing.is_some()
    }

    pub fn tool(&self) -> Option<recording::Tool> {
        self.probe.as_ref()?.tool
    }

    /// The inputs that the recorder can choose from.
    fn inputs(&self) -> &[recording::Input] {
        let choose = self.tool().is_some_and(recording::Tool::can_choose_input);
        let probe = self.probe.as_ref().filter(|_| choose);
        probe.map_or(&[], |probe| &probe.inputs)
    }

    fn missing(&self, chosen: Option<&str>) -> bool {
        chosen.is_some_and(|name| self.inputs().iter().all(|input| input.name != name))
    }

    /// The saved input is gone. Recording waits for it, and never moves to another microphone.
    pub fn input_missing(&self) -> bool {
        self.missing(self.saved.input.as_deref())
    }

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

    /// The device that a recording will use, whatever the form shows.
    pub fn recording_input_label(&self) -> &str {
        let Some(name) = self.saved.input.as_deref() else {
            return "System default";
        };
        let mut known = self.probe.iter().flat_map(|probe| &probe.inputs);
        known
            .find(|input| input.name == name)
            .map_or(name, |input| &input.description)
    }

    /// The words about the recorder, and the menu of inputs where the DM has a choice.
    pub fn recorder(&self) -> (String, Option<Vec<(Option<String>, String)>>) {
        let Some(probe) = &self.probe else {
            return ("Looking for a recorder…".into(), None);
        };
        let Some(tool) = probe.tool else {
            return ("No recorder found. Install pw-record (PipeWire), parecord (PulseAudio) or arecord (ALSA). Notes and the timeline work without one.".into(), None);
        };
        let mut help = format!(
            "Records with {} as 16 kHz mono WAV. Audio goes to Recordings in the session folder.",
            tool.name()
        );
        let chosen = self.chosen_input();
        if !tool.can_choose_input() {
            if chosen.or(self.saved.input.as_deref()).is_none() {
                return (help, None);
            }
            help.push_str(" This recorder uses only the system default. Choose System default and save settings to use it.");
        }
        let mut choices = vec![(None, "System default".to_owned())];
        let inputs = self.inputs().iter();
        choices.extend(inputs.map(|input| (Some(input.name.clone()), input.description.clone())));
        if let Some(name) = chosen.filter(|name| self.missing(Some(name))) {
            choices.push((Some(name.to_owned()), format!("{name} (unavailable)")));
        }
        (help, Some(choices))
    }

    pub fn chosen_input(&self) -> Option<&str> {
        self.draft.input.as_deref()
    }

    pub fn set_input(&mut self, input: Option<String>) {
        self.edit(|draft| draft.input = input);
    }

    pub fn sound_status(&self) -> Option<&'static str> {
        self.sound.as_ref().map(|sound| match sound {
            SoundCheck::Listening(_) => "Listening for two seconds…",
            SoundCheck::Result(words) => words,
        })
    }

    pub fn sound_lock(&self) -> Option<&'static str> {
        if self.recording_now {
            Some("A session is recording.")
        } else if self.probing() {
            Some("Looking for recording devices.")
        } else if self.missing(self.chosen_input()) {
            Some("The selected input is unavailable. Refresh the device list.")
        } else if matches!(self.sound, Some(SoundCheck::Listening(_))) {
            Some("Already checking this input.")
        } else {
            None
        }
    }

    pub fn check_sound(&mut self, ctx: &StateContext) {
        if let (None, Some(tool)) = (self.sound_lock(), self.tool()) {
            let input = self.draft.input.clone();
            let reply = ctx.background(move || tool.check_input(input.as_deref()));
            self.sound = Some(SoundCheck::Listening(reply));
        }
    }
}

/// The form and its file.
impl ProcessingSettings {
    /// The one change of the form. What was said about the old form ends here, and a pasted key
    /// never stays for another service.
    fn set_draft(&mut self, draft: Config) {
        if draft == self.draft {
            return;
        }
        if self.draft.input != draft.input {
            self.sound = None;
        }
        for slot in SLOTS {
            if self.draft.service(slot) != draft.service(slot) {
                self.keys[slot as usize].clear();
            }
        }
        for (old, new, prompt) in [
            (&self.draft.clean_prompt, &draft.clean_prompt, Prompt::Clean),
            (
                &self.draft.review_prompt,
                &draft.review_prompt,
                Prompt::Review,
            ),
        ] {
            if old != new {
                self.acts.changed(prompt.parts().0);
            }
        }
        self.acts.changed(FORM);
        self.just_saved = false;
        self.draft = draft;
    }

    fn edit(&mut self, change: impl FnOnce(&mut Config)) {
        let mut draft = self.draft.clone();
        change(&mut draft);
        self.set_draft(draft);
    }

    pub fn setting(&self, setting: Setting) -> &str {
        match setting {
            Setting::SpeechUrl => &self.draft.speech_url,
            Setting::SpeechModel => &self.draft.speech_model,
            Setting::LlmUrl => &self.draft.llm_url,
            Setting::LlmModel => &self.draft.llm_model,
        }
    }

    pub fn setting_is_blank(&self, setting: Setting) -> bool {
        self.setting(setting).trim().is_empty()
    }

    pub fn prompt(&self, prompt: Prompt) -> &str {
        match prompt {
            Prompt::Clean => &self.draft.clean_prompt,
            Prompt::Review => &self.draft.review_prompt,
        }
    }

    pub fn prompt_changed(&self, prompt: Prompt) -> bool {
        self.prompt(prompt) != prompt.parts().2()
    }

    pub fn set_prompt(&mut self, prompt: Prompt, words: &str) {
        self.edit(|draft| match prompt {
            Prompt::Clean => draft.clean_prompt = words.to_owned(),
            Prompt::Review => draft.review_prompt = words.to_owned(),
        });
    }

    /// Splat's own instructions come back in the form, with Undo of the DM's words.
    pub fn reset_prompt(&mut self, prompt: Prompt) {
        let (field, pass, own) = prompt.parts();
        let words = self.prompt(prompt).to_owned();
        self.set_prompt(prompt, &own());
        self.acts.done(
            field,
            format!("{} instructions are Splat’s own again.", capital(pass)),
            format!("Undo change to {pass} instructions"),
            move |settings: &mut Self| {
                settings.set_prompt(prompt, &words);
                Ok(())
            },
        );
    }

    /// The form's changes, but not a pasted key, come back with Undo.
    pub fn discard_settings(&mut self) {
        let draft = self.draft.clone();
        self.set_draft(self.saved.clone());
        self.keys.iter_mut().for_each(Keys::clear);
        self.choices.clear();
        self.just_saved = false;
        self.save_error = None;
        if draft != self.saved {
            self.acts.done(
                FORM,
                "Discarded the recording and processing changes.",
                "Undo discard of recording and processing changes",
                move |settings: &mut Self| {
                    settings.set_draft(draft.clone());
                    Ok(())
                },
            );
        }
    }

    pub fn selected_service(&self, slot: KeySlot) -> ServiceChoice {
        let (provider, address) = self.draft.service(slot);
        let known = |(_, kind, url, _): &Preset| *kind == provider && *url == address;
        let last = presets(slot).len() - 1;
        let at = presets(slot)[..last].iter().position(known);
        ServiceChoice {
            slot,
            at: at.unwrap_or(last),
        }
    }

    pub fn uses_codex(&self) -> bool {
        self.draft.provider == Provider::CodexCli
    }

    pub fn codex_found(&self) -> bool {
        self.codex_found
    }

    /// Gives the change back when it would drop a pasted key: the DM must agree first.
    pub fn edit_service(&mut self, change: ServiceEdit) -> Option<(KeySlot, ServiceEdit)> {
        let slot = match &change {
            ServiceEdit::Service(choice) => {
                (*choice != self.selected_service(choice.slot)).then_some(choice.slot)
            }
            ServiceEdit::Text(Setting::SpeechUrl, _) => Some(KeySlot::Speech),
            ServiceEdit::Text(Setting::LlmUrl, _) => Some(KeySlot::Llm),
            ServiceEdit::Text(..) => None,
        };
        if let Some(slot) = slot.filter(|slot| self.keys[*slot as usize].pasted()) {
            return Some((slot, change));
        }
        self.apply_service(change);
        None
    }

    pub fn apply_service(&mut self, change: ServiceEdit) {
        let chosen = match change {
            ServiceEdit::Service(chosen) => chosen,
            ServiceEdit::Text(setting, words) => {
                return self.edit(|draft| match setting {
                    Setting::SpeechUrl => draft.speech_url = words,
                    Setting::SpeechModel => draft.speech_model = words,
                    Setting::LlmUrl => draft.llm_url = words,
                    Setting::LlmModel => draft.llm_model = words,
                });
            }
        };
        let current = self.selected_service(chosen.slot);
        if chosen == current {
            return;
        }
        self.choices.retain(|(choice, _)| *choice != current);
        self.choices.push((current, self.draft.clone()));
        let (_, provider, url, model) = presets(chosen.slot)[chosen.at];
        let known = self.choices.iter().find(|(choice, _)| *choice == chosen);
        let from = known.map_or_else(
            || Config {
                provider,
                speech_url: url.into(),
                speech_model: model.into(),
                llm_url: url.into(),
                llm_model: model.into(),
                ..Config::default()
            },
            |(_, form)| form.clone(),
        );
        self.edit(|draft| match chosen.slot {
            KeySlot::Speech => {
                draft.speech_url = from.speech_url;
                draft.speech_model = from.speech_model;
            }
            KeySlot::Llm => {
                draft.provider = from.provider;
                draft.llm_url = from.llm_url;
                draft.llm_model = from.llm_model;
            }
        });
    }

    pub fn settings_draft(&self) -> bool {
        self.draft != self.saved
    }

    pub fn pasted_keys(&self) -> bool {
        self.keys.iter().any(Keys::pasted)
    }

    pub fn pasted_key(&self, slot: KeySlot) -> bool {
        self.keys[slot as usize].pasted()
    }

    pub fn settings_unsaved(&self) -> bool {
        self.settings_draft() || self.pasted_keys()
    }

    pub fn save_state(&self) -> Save<'static> {
        let shown = SLOTS.map(|slot| self.draft_key(slot).map(|key| &key.state));
        let any = |which: fn(&KeyState) -> bool| shown.iter().flatten().any(|key| which(key));
        let changed = self.settings_unsaved();
        let key_failed = self.just_saved && any(|key| matches!(key, KeyState::NotSaved(_)));
        let waits = self.key_wait().or(match self.file {
            FileState::Unreadable(_) => Some("Read the settings file again, or replace it, first."),
            FileState::Gone => Some("Make the settings file again first."),
            _ => None,
        });
        Save {
            changed,
            waits: waits.map(Into::into),
            conflict: matches!(self.file, FileState::Conflict(_)),
            failed: self.save_error.is_some() || key_failed,
            saved: self.just_saved && !any(|key| matches!(key, KeyState::Saving(_))),
            ..Save::default()
        }
    }

    /// One Save for the whole form and its pasted keys.
    pub fn save_settings(&mut self) {
        if self.save_state().can_save() {
            self.save_form(false);
        }
    }

    /// Asks before any write that would replace a saved key (`take_replacement`).
    fn save_form(&mut self, repair: bool) {
        if self.key_wait().is_some() {
            return;
        }
        let keys: Vec<KeyRow> = SLOTS
            .into_iter()
            .filter(|slot| self.keys[*slot as usize].pasted())
            .filter_map(|slot| self.draft_key(slot))
            .map(|key| self.key_row(key))
            .collect();
        if keys.is_empty() {
            self.commit(repair);
        } else {
            self.replacing = Some(KeyReplacement { keys, repair });
        }
    }

    pub fn take_replacement(&mut self) -> Option<KeyReplacement> {
        self.replacing.take()
    }

    pub fn confirm_replacement(&mut self, agreed: &KeyReplacement) {
        if self.key_wait().is_none() {
            self.commit(agreed.repair);
        }
    }

    fn commit(&mut self, repair: bool) {
        self.save_error = None;
        if let Err(words) = self.write_file(repair) {
            self.save_error = words;
            return;
        }
        self.saved = self.draft.clone();
        self.choices.clear();
        self.focus = None;
        self.just_saved = true;
        self.acts.changed(FORM);
        for slot in SLOTS {
            let keys = &mut self.keys[slot as usize];
            if keys.pasted()
                && let Some(service) = self.saved.key_service(slot)
            {
                let secret = Zeroizing::new(keys.typing.trim().to_owned());
                keys.clear();
                self.save_key(service, secret);
            }
        }
    }

    /// Writes only over the bytes that Splat read. After an outside edit, one more try with the
    /// merged form, unless the edit took the service from under a pasted key. `Err(None)`: the
    /// file's own state says why.
    fn write_file(&mut self, repair: bool) -> Result<(), Option<String>> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        let pasted = SLOTS.map(|slot| self.keys[slot as usize].pasted());
        for _ in 0..2 {
            let broken = matches!(self.file, FileState::Unreadable(_) | FileState::Gone);
            if repair != broken || matches!(self.file, FileState::Conflict(_)) {
                break;
            }
            // A field that Splat does not know stays.
            let seen = self.seen.as_deref();
            let mut object: Map<String, Value> = seen
                .and_then(|bytes| serde_json::from_slice(bytes).ok())
                .unwrap_or_default();
            object.extend(fields(&self.draft));
            let bytes = serde_json::to_vec_pretty(&object).map_err(|e| Some(e.to_string()))?;
            match file_batch::write(&path, seen, &bytes) {
                Written::Done(()) => {
                    self.seen = Some(bytes);
                    self.file = FileState::InStep;
                    return Ok(());
                }
                Written::Refused(reason) if reason.changed() => self.read_file(),
                outcome => {
                    let mut words = outcome.words(&path).unwrap_or_default();
                    if self.pasted_keys() {
                        words.push_str(" No keys changed.");
                    }
                    return Err(Some(words));
                }
            }
            let lost: String = SLOTS
                .into_iter()
                .filter(|slot| pasted[*slot as usize] && !self.keys[*slot as usize].pasted())
                .map(|slot| {
                    let task = task(slot);
                    format!(" The {task} service changed outside Splat. Check the address and paste the {task} key again.")
                })
                .collect();
            if !lost.is_empty() {
                return Err(Some(format!("No keys changed.{lost}")));
            }
            if repair {
                break;
            }
        }
        let again = "The settings file changed again. Check it and try again.";
        Err((self.file == FileState::InStep).then(|| again.into()))
    }

    /// Reads the file, and puts the DM's edits over it. A field that only one side changed takes
    /// that side's value. A field that both changed waits for the DM's choice.
    fn read_file(&mut self) {
        let Some(path) = &self.path else { return };
        let bytes = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                let words = splat_content::file_fault::on_read(path)(e);
                self.file = FileState::Unreadable(words);
                return;
            }
        };
        let had_file = self.seen.is_some();
        self.seen = bytes;
        let file = match &self.seen {
            Some(bytes) => serde_json::from_slice(bytes).ok(),
            None if had_file => {
                self.file = FileState::Gone;
                return;
            }
            None => Some(Config::default()),
        };
        let Some(file) = file else {
            self.file = FileState::Unreadable(format!("{} could not be read.", self.file_name()));
            return;
        };
        let edits = self.edits();
        self.choices.clear();
        self.saved = file;
        self.file = FileState::InStep;
        self.apply_edits(edits);
    }

    fn file_name(&self) -> String {
        let name = self.path.as_ref().and_then(|path| path.file_name());
        name.map_or("The settings file".into(), |name| {
            name.to_string_lossy().into_owned()
        })
    }

    fn edits(&self) -> Edits {
        let mut saved = fields(&self.saved);
        let conflicts: &[(String, Value)] = match &self.file {
            FileState::Conflict(conflicts) => conflicts,
            _ => &[],
        };
        fields(&self.draft)
            .into_iter()
            .filter_map(|(field, mine)| {
                let before = saved.remove(&field).unwrap_or_default();
                let conflict = conflicts.iter().any(|(name, _)| *name == field);
                let edit = Edit {
                    before,
                    mine,
                    conflict,
                };
                (edit.before != edit.mine).then_some((field, edit))
            })
            .collect()
    }

    fn apply_edits(&mut self, mut edits: Edits) {
        let mut merged = fields(&self.saved);
        let mut conflicts = Vec::new();
        for (field, value) in &mut merged {
            let Some(edit) = edits.remove(field).filter(|edit| edit.mine != *value) else {
                continue;
            };
            let theirs = std::mem::replace(value, edit.mine);
            if edit.conflict || edit.before != theirs {
                conflicts.push((field.clone(), theirs));
            }
        }
        if let Ok(draft) = serde_json::from_value(Value::Object(merged)) {
            self.set_draft(draft);
        }
        if !conflicts.is_empty() && self.file == FileState::InStep {
            self.file = FileState::Conflict(conflicts);
        }
    }

    /// Keeps the form's edits through a close or a crash. No key goes into a draft.
    pub fn recover(&mut self, drafts: &mut recovery::Drafts) {
        if !self.started {
            return;
        }
        let (claim, kept) =
            drafts.claim::<(bool, Edits)>(&self.recovery, recovery::Kind::RECORDING);
        if let Some((had_file, edits)) = kept {
            self.apply_edits(edits);
            if had_file && self.seen.is_none() && self.file == FileState::InStep {
                self.file = FileState::Gone;
            }
        }
        let had_file = self.seen.is_some() || self.file == FileState::Gone;
        claim.changes(drafts, self.settings_draft(), || (had_file, self.edits()));
    }

    pub fn file_choice(&mut self, press: Press) {
        match (press, &self.file) {
            (Press::ReadAgain, FileState::Unreadable(_)) => self.read_file(),
            (Press::Replace | Press::MakeAgain, _) => self.save_form(true),
            (Press::KeepMine, FileState::Conflict(_)) => self.file = FileState::InStep,
            (Press::UseFile, FileState::Conflict(conflicts)) => {
                let mut merged = fields(&self.draft);
                merged.extend(conflicts.iter().cloned());
                if let Ok(draft) = serde_json::from_value(Value::Object(merged)) {
                    self.set_draft(draft);
                }
                self.file = FileState::InStep;
            }
            _ => {}
        }
    }

    /// Both versions of the fields in conflict: a title, the form's words, the file's words.
    pub fn comparison(&self) -> Option<(String, [String; 2])> {
        let FileState::Conflict(conflicts) = &self.file else {
            return None;
        };
        let draft = fields(&self.draft);
        let side = |words: &dyn Fn(&str, &Value) -> String| {
            let all: Vec<_> = conflicts
                .iter()
                .map(|(field, file)| words(field, file))
                .collect();
            all.join("\n\n")
        };
        let mine = |field: &str, _: &Value| value_words(&draft[field]).to_owned();
        let theirs = |_: &str, file: &Value| value_words(file).to_owned();
        if let [(field, _)] = conflicts.as_slice() {
            return Some((field_words(field).to_owned(), [side(&mine), side(&theirs)]));
        }
        let titled = |field: &str, words: String| format!("{}\n{words}", field_words(field));
        let sides = [
            side(&|field, file| titled(field, mine(field, file))),
            side(&|field, file| titled(field, theirs(field, file))),
        ];
        Some(("Recording settings".to_owned(), sides))
    }

    /// The lines under the form.
    pub fn notes(&self) -> Vec<Note> {
        let mut notes: Vec<Note> = Vec::new();
        match &self.file {
            FileState::InStep => {}
            FileState::Unreadable(why) => notes.push((
                Tone::Error,
                format!("{why} Splat keeps it, and Save waits. Fix it and read it again, or replace it with these settings."),
                &[
                    ("Read it again", Press::ReadAgain),
                    ("Replace it with these settings", Press::Replace),
                ],
            )),
            FileState::Gone => notes.push((
                Tone::Error,
                format!(
                    "{} is gone. Save waits until you make it again with these settings.",
                    self.file_name()
                ),
                &[("Make it again", Press::MakeAgain)],
            )),
            FileState::Conflict(conflicts) => {
                let what = match conflicts.as_slice() {
                    [(field, file)] => {
                        let words = value_words(file).replace(char::is_control, " ");
                        let short: String = words.chars().take(60).collect();
                        let more = if short.len() < words.len() { "…" } else { "" };
                        format!("{} in the file: “{short}{more}”", field_words(field))
                    }
                    many => format!("{} settings differ", many.len()),
                };
                notes.push((
                    Tone::Warning,
                    format!("The settings file changed outside Splat where you changed it too. {what}. Choose whose words stay."),
                    &[
                        ("Compare changes", Press::Compare),
                        ("Keep mine", Press::KeepMine),
                        ("Use the file’s words", Press::UseFile),
                    ],
                ));
            }
        }
        if let Some(error) = &self.save_error {
            notes.push((
                Tone::Error,
                format!("These settings were not saved. {error}"),
                &[],
            ));
        }
        if self.recording_now && self.tool().is_some_and(recording::Tool::can_choose_input) {
            notes.push((
                Tone::Info,
                "A new input applies to the next recording. Stop and record again to use it."
                    .into(),
                &[],
            ));
        }
        let changed = |slot| self.draft.service(slot) != self.saved.service(slot);
        if SLOTS.into_iter().any(changed) {
            notes.push((
                Tone::Info,
                "Select Save settings to switch services.".into(),
                &[],
            ));
        } else if let Some(SettingsLink { words, key }) = self.problem(AudioPlan::All) {
            let place = match key.map(|key| key.slot) {
                Some(KeySlot::Speech) => " under Speech service to transcribe audio",
                Some(KeySlot::Llm) => " under Transcript and summary",
                None => "",
            };
            let words = words.trim_end_matches('.').replace(" in Settings", place);
            notes.push((Tone::Info, format!("{words}."), &[]));
        }
        notes
    }
}

/// The keys, each for one service only.
impl ProcessingSettings {
    pub fn check_keys(&mut self, slot: KeySlot) {
        let vault = self.vault.clone();
        let reply = in_background(&self.wake, move || vault.list(slot));
        self.keys[slot as usize].listing = Listing::Checking(reply);
    }

    fn key_of(&self, config: &Config, slot: KeySlot) -> Option<&Key> {
        self.keys[slot as usize].find(&config.key_service(slot)?)
    }

    fn draft_key(&self, slot: KeySlot) -> Option<&Key> {
        self.key_of(&self.draft, slot)
    }

    pub fn has_key(&self, slot: KeySlot) -> bool {
        self.key_of(&self.saved, slot).is_some_and(Key::usable)
    }

    fn save_key(&mut self, service: KeyService, secret: Secret) {
        let (vault, held, owner) = (self.vault.clone(), secret.clone(), service.clone());
        let reply = in_background(&self.wake, move || vault.save(&service, &secret));
        let keys = &mut self.keys[owner.slot as usize].all;
        let kept = keys.iter().any(|key| key.service == owner && key.kept);
        keys.retain(|key| key.service != owner);
        keys.push(Key {
            service: owner,
            held: Some(held),
            kept,
            state: KeyState::Saving(reply),
        });
    }

    /// Why a pasted key cannot be saved now.
    fn key_wait(&self) -> Option<&'static str> {
        SLOTS.into_iter().find_map(|slot| {
            let keys = &self.keys[slot as usize];
            if !keys.pasted() {
                None
            } else if self.draft.key_service(slot).is_none() {
                Some("Enter a valid service address before saving a key.")
            } else if keys.busy() {
                Some("Wait for the previous key change to finish.")
            } else {
                match keys.listing {
                    Listing::Ready => None,
                    Listing::Checking(_) => Some("Checking for a saved key…"),
                    Listing::Failed(_) => {
                        Some("Check the saved keys again before saving a new key.")
                    }
                }
            }
        })
    }

    fn key_row(&self, key: &Key) -> KeyRow {
        let KeyService {
            slot,
            provider,
            address,
        } = &key.service;
        let api = match provider {
            Provider::Anthropic => "Anthropic",
            _ => "OpenAI-compatible service",
        };
        let name = format!("{} key ({})", task(*slot), service_name(*provider, address));
        let busy = self.keys[*slot as usize].busy();
        let wait = busy.then_some("Wait for the previous key change to finish.");
        KeyRow {
            service: key.service.clone(),
            name: capital(&name),
            remove: format!("Remove {name}"),
            detail: format!("{api} · {}", shown_address(address)),
            temporary: key.held.is_some() && key.pending().is_none(),
            pending: key.pending().or(wait),
            error: key.fault(),
        }
    }

    /// The keys that the form's own fields do not show.
    pub fn other_keys(&self) -> Vec<KeyRow> {
        let shown = SLOTS.map(|slot| self.draft.key_service(slot));
        self.keys
            .iter()
            .flat_map(|keys| &keys.all)
            .filter(|key| !shown.contains(&Some(key.service.clone())))
            .map(|key| self.key_row(key))
            .collect()
    }

    /// The list of saved keys: `Some(Ok)` while Splat checks it, `Some(Err)` when it failed.
    pub fn listing(&self, slot: KeySlot) -> Option<Result<&'static str, &str>> {
        match &self.keys[slot as usize].listing {
            Listing::Ready => None,
            Listing::Checking(_) => Some(Ok("Checking saved keys…")),
            Listing::Failed(error) => Some(Err(error)),
        }
    }

    pub fn key_view(&self, slot: KeySlot) -> KeyView {
        let keys = &self.keys[slot as usize];
        let key = self.draft_key(slot);
        let (provider, address) = self.draft.service(slot);
        let other = match keys.all.as_slice() {
            [only] if key.is_none() && !keys.pasted() && !super::is_local(address) => Some(only),
            _ => None,
        };
        let (pending, fault) = match self.listing(slot) {
            Some(Ok(words)) => (Some(words), None),
            Some(Err(error)) => (None, Some(error.to_owned())),
            None => (key.and_then(Key::pending), key.and_then(Key::fault)),
        };
        let remove = key.filter(|_| !keys.busy()).map(|key| self.key_row(key));
        let failed = matches!(keys.listing, Listing::Failed(_));
        KeyView {
            typing: keys.typing.to_string(),
            revision: keys.revision,
            saved: key.is_some_and(|key| matches!(key.state, KeyState::Rest)),
            fits: key.is_some_and(Key::usable),
            retry: failed || !keys.pasted() && remove.as_ref().is_some_and(|row| row.temporary),
            remove,
            pending,
            for_another: other.map(|key| {
                format!(
                    "This key is for {}, so Splat will not send it to {}.",
                    service_name(key.service.provider, &key.service.address),
                    service_name(provider, address)
                )
            }),
            fault,
        }
    }

    /// Edits belong to the field that sent them. A field for another service has another number.
    pub fn edit_key(&mut self, slot: KeySlot, revision: u64, words: &str) -> bool {
        let keys = &mut self.keys[slot as usize];
        if keys.revision != revision || *keys.typing == words {
            return false;
        }
        keys.typing = Zeroizing::new(words.to_owned());
        self.just_saved = false;
        self.acts.changed(FORM);
        true
    }

    /// Checks the list again, or saves the held key of the form's service again.
    pub fn retry_key(&mut self, slot: KeySlot) {
        if matches!(self.keys[slot as usize].listing, Listing::Failed(_)) {
            self.check_keys(slot);
        } else if let Some(key) = self.draft_key(slot) {
            let row = self.key_row(key);
            self.save_again(&row);
        }
    }

    pub fn save_again(&mut self, row: &KeyRow) {
        let keys = &self.keys[row.service.slot as usize];
        if !keys.busy()
            && let Some(key) = keys.find(&row.service)
            && let Some(secret) = key.held.clone()
        {
            self.save_key(row.service.clone(), secret);
        }
    }

    /// Forgets a held key and shows the saved one under it, else removes the saved key.
    pub fn remove_key(&mut self, row: &KeyRow) {
        let keys = &mut self.keys[row.service.slot as usize];
        if keys.busy() {
            return;
        }
        let Some(at) = keys.all.iter().position(|key| key.service == row.service) else {
            return;
        };
        let key = &mut keys.all[at];
        if key.held.is_none() {
            let (vault, service) = (self.vault.clone(), key.service.clone());
            let reply = in_background(&self.wake, move || vault.forget(&service));
            key.state = KeyState::Removing(reply);
        } else if key.kept {
            *key = Key::saved(row.service.clone());
        } else {
            keys.all.remove(at);
        }
    }

    /// A key that only this window holds: the DM must know before the window closes.
    pub fn key_close_warning(&self) -> Option<String> {
        if self.keys.iter().any(Keys::busy) {
            return Some("Closing now may interrupt saving or removing an API key.".into());
        }
        let mut names = Vec::new();
        for slot in SLOTS {
            let keys = &self.keys[slot as usize];
            let (provider, address) = self.draft.service(slot);
            let typed = keys.pasted().then_some((provider, address));
            let held = keys.all.iter().filter(|key| key.held.is_some());
            let held = held.map(|key| (key.service.provider, key.service.address.as_str()));
            for (provider, address) in typed.into_iter().chain(held) {
                let task = capital(task(slot));
                let name = format!("{task} key ({})", service_name(provider, address));
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        (!names.is_empty()).then(|| format!("{} will be lost on close.", names.join(", ")))
    }

    /// The first thing that a job needs, and the service that needs a key.
    pub fn problem(&self, plan: AudioPlan) -> Option<SettingsLink> {
        let words = |words: String| Some(SettingsLink { words, key: None });
        if let Some(reason) = self.saved.problem(plan) {
            return words(reason);
        }
        let codex = self.saved.provider == Provider::CodexCli;
        let needs = |slot| !self.has_key(slot) && !super::is_local(self.saved.service(slot).1);
        let slot = if plan.sends_audio() && needs(KeySlot::Speech) {
            KeySlot::Speech
        } else if codex && !self.codex_found {
            return words("The codex command was not found. Install Codex, or choose another transcript and summary service in Settings.".into());
        } else if !codex && needs(KeySlot::Llm) {
            KeySlot::Llm
        } else {
            return None;
        };
        let (provider, address) = self.saved.service(slot);
        let words = match service_name(provider, address) {
            "OpenAI" => "Save an OpenAI key in Settings".to_owned(),
            name => format!("Save a key for {name} in Settings"),
        };
        Some(SettingsLink {
            words,
            key: self.saved.key_service(slot),
        })
    }

    /// Takes the keys of the saved services now, and reads them on the worker.
    pub(crate) fn key_loader(
        &self,
        plan: AudioPlan,
    ) -> impl FnOnce(&mut Request) -> Result<(), String> + Send + 'static + use<> {
        let vault = self.vault.clone();
        let source = |slot| {
            let key = self.key_of(&self.saved, slot).filter(|key| key.usable())?;
            Some((key.service.clone(), key.held.clone()))
        };
        let speech = plan
            .sends_audio()
            .then(|| source(KeySlot::Speech))
            .flatten();
        let llm = source(KeySlot::Llm);
        move |request| {
            let config = request.config.clone();
            let load = |key: Option<(KeyService, Option<Secret>)>| {
                let Some((service, held)) = key else {
                    return Ok(None);
                };
                let secret = match held {
                    Some(secret) => Some(secret),
                    None => vault.load(&service)?,
                };
                secret
                    .filter(|_| config.key_service(service.slot) == Some(service))
                    .map(Some)
                    .ok_or("The saved key changed. Check the service and key in Settings.")
                    .map_err(str::to_owned)
            };
            request.speech_key = load(speech)?;
            request.llm_key = load(llm)?;
            Ok(())
        }
    }

    pub fn focus_recording(&mut self, destination: RecordingDestination) {
        self.focus = Some(destination);
    }

    pub fn clear_focus(&mut self) {
        self.focus = None;
    }

    pub fn take_focus_input(&mut self) -> bool {
        let input = |focus: &mut _| matches!(focus, RecordingDestination::Input);
        self.focus.take_if(input).is_some()
    }

    /// The key that the DM came to paste, and whether the form shows its service.
    fn wanted_key(&self, slot: KeySlot) -> Option<(&KeyService, bool)> {
        let Some(RecordingDestination::Processing(SettingsLink { key: Some(key), .. })) =
            &self.focus
        else {
            return None;
        };
        let shown = self.draft.key_service(slot);
        (key.slot == slot).then(|| (key, shown.as_ref() == Some(key)))
    }

    pub fn key_mismatch(&self, slot: KeySlot) -> Option<String> {
        let (wanted, false) = self.wanted_key(slot)? else {
            return None;
        };
        let name = service_name(wanted.provider, &wanted.address);
        Some(format!(
            "The recording needs a key for {name}. Your draft uses a different service. Check the service before pasting a key."
        ))
    }

    pub fn take_focus_key(&mut self, slot: KeySlot) -> bool {
        let take = matches!(self.wanted_key(slot), Some((_, true)));
        if take {
            self.focus = None;
        }
        take
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ProcessingSettings {
    pub fn simulate_no_recorder(&mut self) {
        self.recorder_offline = true;
        self.probing = None;
        self.probe = Some(Probe {
            tool: None,
            inputs: Vec::new(),
        });
    }

    pub fn simulate_recorder_plugged_in(&mut self) {
        self.recorder_offline = false;
    }

    pub fn simulate_matching_microphones(&mut self) {
        let mut probe = recording::probe().recv().unwrap();
        for input in &mut probe.inputs {
            input.description = "USB microphone".into();
        }
        probe.label_inputs();
        self.probe = Some(probe);
    }

    pub fn simulate_input(&mut self, name: &str) {
        self.saved.input = Some(name.to_owned());
        self.draft.input = Some(name.to_owned());
    }

    pub fn simulate_prompt_conflict(&mut self, mine: &str, theirs: &str) {
        self.set_prompt(Prompt::Clean, mine);
        let edits = self.edits();
        self.saved.clean_prompt = theirs.to_owned();
        self.apply_edits(edits);
    }

    pub fn simulate_failed_key_save(&mut self, slot: KeySlot) {
        let service = self.draft.key_service(slot).expect("service with a key");
        self.save_key(service, Zeroizing::new("failed-key-fixture".into()));
        let key = self.keys[slot as usize].all.last_mut();
        key.unwrap().state = KeyState::NotSaved("Locked.".into());
    }

    /// Both keys saved for the services in use.
    pub fn simulate_keys(&mut self) {
        for slot in SLOTS {
            if let Some(service) = self.saved.key_service(slot) {
                self.vault.save(&service, "fixture").expect("fixture key");
                let keys = &mut self.keys[slot as usize];
                keys.listing = Listing::Ready;
                keys.all.retain(|key| key.service != service);
                keys.all.push(Key::saved(service));
            }
        }
        self.set_draft(self.saved.clone());
        self.keys.iter_mut().for_each(Keys::clear);
    }

    pub fn choose_service(&mut self, slot: KeySlot, name: &str) {
        let (choice, _) = ServiceChoice::menu(slot)
            .find(|(_, words)| *words == name)
            .expect("a listed service");
        self.apply_service(ServiceEdit::Service(choice));
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes the settings file and an outside edit in a temporary folder"
    )]
    use super::KeySlot::{Llm, Speech};
    use super::*;

    struct Fixture {
        settings: ProcessingSettings,
        path: PathBuf,
        _folder: tempfile::TempDir,
    }

    impl std::ops::Deref for Fixture {
        type Target = ProcessingSettings;
        fn deref(&self) -> &ProcessingSettings {
            &self.settings
        }
    }

    impl std::ops::DerefMut for Fixture {
        fn deref_mut(&mut self) -> &mut ProcessingSettings {
            &mut self.settings
        }
    }

    impl Fixture {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("session-processing.json");
            let settings = opened(&path);
            Self {
                settings,
                path,
                _folder: folder,
            }
        }

        fn on_disk(&self) -> Value {
            serde_json::from_slice(&fs::read(&self.path).unwrap()).unwrap()
        }

        /// Another program changes one field of the file.
        fn outside(&self, field: &str, value: impl Into<Value>) {
            let mut file = self.on_disk();
            file[field] = value.into();
            fs::write(&self.path, file.to_string()).unwrap();
        }

        fn set(&mut self, setting: Setting, words: &str) {
            self.apply_service(ServiceEdit::Text(setting, words.into()));
        }

        fn paste(&mut self, slot: KeySlot, words: &str) {
            let revision = self.key_view(slot).revision;
            self.edit_key(slot, revision, words);
        }

        fn undo(&mut self, object: &str) {
            let id = self.acts.of(object).expect("a result").id;
            crate::design::acts::undo(&mut self.settings, |s| &mut s.acts, id);
        }

        /// What a job would send to the service in use.
        fn sent(&self, slot: KeySlot) -> Option<String> {
            let mut request = Request {
                recording: PathBuf::new(),
                config: self.in_use().clone(),
                context: String::new(),
                speech_hint: String::new(),
                speech_key: None,
                llm_key: None,
                codex_program: PathBuf::new(),
                replace: None,
            };
            self.key_loader(AudioPlan::All)(&mut request).unwrap();
            let key = match slot {
                Speech => request.speech_key,
                Llm => request.llm_key,
            };
            key.map(|key| key.to_string())
        }

        fn finish_keys(&mut self) {
            let started = Instant::now();
            while SLOTS.iter().any(|slot| {
                let keys = &self.keys[*slot as usize];
                keys.busy() || matches!(keys.listing, Listing::Checking(_))
            }) {
                self.keys.iter_mut().for_each(Keys::poll);
                assert!(started.elapsed().as_secs() < 5, "keyring reply");
                std::thread::yield_now();
            }
        }

        fn said(&self) -> String {
            let words = self.notes().into_iter().map(|(_, words, _)| words);
            words.collect::<Vec<_>>().join("\n")
        }
    }

    fn opened(path: &std::path::Path) -> ProcessingSettings {
        let mut settings = ProcessingSettings {
            path: Some(path.to_owned()),
            started: true,
            codex_found: true,
            ..ProcessingSettings::default()
        };
        settings.read_file();
        settings
    }

    #[test]
    fn edits_wait_for_save_and_a_save_keeps_an_outside_edit() {
        use Setting::SpeechModel;
        let mut form = Fixture::new();
        let mut drafts = recovery::Drafts::new(None);
        form.set_prompt(Prompt::Clean, "My words.");
        form.paste(Speech, "private-key");
        form.recover(&mut drafts);
        assert!(!serde_json::to_string(&drafts).unwrap().contains("private"));
        drafts.restart();
        form.settings = opened(&form.path);
        form.recover(&mut drafts);
        assert_eq!(form.prompt(Prompt::Clean), "My words.");
        assert!(!form.path.exists(), "an edit writes nothing");
        form.save_settings();
        form.recover(&mut drafts);
        assert!(drafts.is_empty());
        assert_eq!(form.on_disk()["clean_prompt"], "My words.");
        assert_eq!(form.save_state().word().1, "Saved");

        // Reset, Discard and their Undo change only the form.
        form.reset_prompt(Prompt::Clean);
        form.outside("llm_model", "edited outside");
        form.undo("clean_prompt");
        assert_eq!(form.prompt(Prompt::Clean), "My words.");
        assert_eq!(form.on_disk()["llm_model"], "edited outside");
        form.set(SpeechModel, "mine");
        form.discard_settings();
        assert!(!form.settings_unsaved());
        form.undo(FORM);
        assert_eq!(form.setting(SpeechModel), "mine");
        form.discard_settings();
        form.set(SpeechModel, "mine");
        assert!(form.acts.is_empty(), "the next edit ends the Undo");

        // Each side's own fields merge, and a field that Splat does not know stays.
        form.outside("later_setting", 7);
        form.save_settings();
        let file = form.on_disk();
        assert_eq!(file["llm_model"], "edited outside");
        assert_eq!(file["speech_model"], "mine");
        assert_eq!(file["later_setting"], 7);

        // A field that both sides changed waits for the DM, also after a crash.
        form.set(SpeechModel, "mine again");
        form.recover(&mut drafts);
        form.outside("speech_model", "theirs");
        for _ in 0..2 {
            drafts.restart();
            form.settings = opened(&form.path);
            form.recover(&mut drafts);
            form.save_settings();
            assert_eq!(form.on_disk()["speech_model"], "theirs");
            assert!(form.said().contains("theirs"));
            assert_eq!(form.setting(SpeechModel), "mine again");
        }
        form.file_choice(Press::UseFile);
        assert_eq!(form.setting(SpeechModel), "theirs");
        form.set(SpeechModel, "mine");
        form.outside("speech_model", "theirs again");
        form.save_settings();
        form.file_choice(Press::KeepMine);
        form.save_settings();
        assert_eq!(form.on_disk()["speech_model"], "mine");
    }

    #[test]
    fn a_broken_or_missing_file_waits_for_the_dm() {
        let mut form = Fixture::new();
        form.save_form(false);
        form.simulate_keys();
        form.set(Setting::SpeechModel, "mine");
        fs::write(&form.path, "{ not settings").unwrap();
        for _ in 0..2 {
            form.save_settings();
            form.file_choice(Press::ReadAgain);
        }
        assert_eq!(fs::read(&form.path).unwrap(), b"{ not settings");
        assert!(form.said().contains("session-processing.json"));
        form.paste(Speech, "replacement");
        form.file_choice(Press::Replace);
        let agreed = form.take_replacement().expect("ask before a key goes");
        // The DM repairs the file while Splat asks.
        fs::write(&form.path, r#"{"repaired": true}"#).unwrap();
        form.confirm_replacement(&agreed);
        assert_eq!(fs::read(&form.path).unwrap(), br#"{"repaired": true}"#);
        assert_eq!(form.key_view(Speech).typing, "replacement");
        form.paste(Speech, "");
        form.file_choice(Press::Replace);
        assert_eq!(form.on_disk()["speech_model"], "mine");

        fs::remove_file(&form.path).unwrap();
        form.set(Setting::SpeechModel, "after delete");
        form.save_settings();
        form.save_settings();
        assert!(!form.path.exists() && form.said().contains("is gone"));
        form.file_choice(Press::MakeAgain);
        assert_eq!(form.on_disk()["speech_model"], "after delete");

        // A write that fails keeps the form and the pasted key.
        fs::remove_file(&form.path).unwrap();
        fs::create_dir(&form.path).unwrap();
        form.set(Setting::SpeechModel, "not saved");
        form.paste(Speech, "pasted");
        form.save_settings();
        assert_eq!(form.setting(Setting::SpeechModel), "not saved");
        assert_eq!(form.in_use().speech_model, "after delete");
        assert_eq!(form.key_view(Speech).typing, "pasted");
    }

    #[test]
    fn a_key_goes_only_to_the_service_it_was_saved_for() {
        for (slot, other) in [(Speech, "Groq"), (Llm, "Anthropic")] {
            let mut form = Fixture::new();
            form.choose_service(slot, "OpenAI");
            form.paste(slot, "first");
            form.save_settings();
            form.finish_keys();
            assert_eq!(form.sent(slot).as_deref(), Some("first"));

            // The pasted key goes with its service, and only after the DM agrees.
            form.paste(slot, "pasted");
            let old = form.key_view(slot).revision;
            let menu = ServiceChoice::menu(slot);
            let (groq, _) = { menu }.find(|(_, name)| *name == other).unwrap();
            let (_, change) = form.edit_service(ServiceEdit::Service(groq)).unwrap();
            assert_eq!(form.key_view(slot).typing, "pasted");
            form.apply_service(change);
            assert!(!form.edit_key(slot, old, "late"), "the old field is gone");
            assert!(form.key_view(slot).typing.is_empty());
            form.save_settings();
            assert_eq!(form.sent(slot), None);
            let warning = form.key_view(slot).for_another.unwrap();
            assert!(warning.contains("OpenAI") && warning.contains(other));

            // A locked keyring: the key works until Splat closes, and never shows in words.
            let service = form.draft.key_service(slot);
            form.vault.lock(service.as_ref());
            form.paste(slot, "private-2");
            form.save_settings();
            assert!(form.key_close_warning().is_some());
            form.finish_keys();
            assert_eq!(form.sent(slot).as_deref(), Some("private-2"));
            assert_eq!(form.save_state().word().1, "Not saved");
            let lost = form.key_close_warning().unwrap();
            assert!(lost.contains(other) && !lost.contains("private-2"));
            assert!(
                !fs::read_to_string(&form.path)
                    .unwrap()
                    .contains("private-2")
            );
            form.vault.lock(None);
            form.retry_key(slot);
            form.finish_keys();
            assert!(form.key_view(slot).saved && form.key_close_warning().is_none());

            // A replacement asks first. A held one goes, and the saved one shows again.
            form.paste(slot, "third");
            form.vault.lock(service.as_ref());
            form.save_settings();
            assert_eq!(form.sent(slot).as_deref(), Some("private-2"));
            let agreed = form.take_replacement().unwrap();
            form.confirm_replacement(&agreed);
            form.finish_keys();
            assert_eq!(form.sent(slot).as_deref(), Some("third"));
            let held = form.key_view(slot).remove.unwrap();
            form.remove_key(&held);
            assert_eq!(form.sent(slot).as_deref(), Some("private-2"));

            // A key that could not go is not sent.
            let saved = form.key_view(slot).remove.unwrap();
            form.remove_key(&saved);
            assert_eq!(form.sent(slot), None);
            form.finish_keys();
            assert!(form.key_view(slot).fault.is_some() && form.sent(slot).is_none());
            form.vault.lock(None);
            form.remove_key(&saved);
            form.finish_keys();
            assert!(form.key_view(slot).remove.is_none());
            form.choose_service(slot, "OpenAI");
            form.save_settings();
            assert_eq!(form.sent(slot).as_deref(), Some("first"));

            // An outside edit of the service takes the pasted key's field away.
            form.paste(slot, "fourth");
            let field = ["speech_url", "llm_url"][slot as usize];
            form.outside(field, "https://other.example");
            form.save_settings();
            let agreed = form.take_replacement().unwrap();
            form.confirm_replacement(&agreed);
            assert!(form.key_view(slot).typing.is_empty());
            assert!(form.said().contains("No keys changed.") && form.sent(slot).is_none());
        }
    }

    #[test]
    fn a_missing_key_link_shows_its_own_service() {
        let mut form = Fixture::new();
        assert!(
            form.said()
                .contains("Save an OpenAI key under Speech service")
        );
        assert_eq!(form.problem(AudioPlan::TranscriptOnly), None);
        let link = form.problem(AudioPlan::All).unwrap();
        form.choose_service(Speech, "Groq");
        form.set(Setting::SpeechModel, "my Groq model");
        form.focus_recording(RecordingDestination::Processing(link));
        assert!(form.key_mismatch(Speech).unwrap().contains("OpenAI"));
        assert!(!form.take_focus_key(Speech));
        form.choose_service(Speech, "OpenAI");
        assert!(form.take_focus_key(Speech) && !form.take_focus_key(Speech));
        form.choose_service(Speech, "Groq");
        assert_eq!(form.setting(Setting::SpeechModel), "my Groq model");
    }

    #[test]
    fn a_recording_waits_for_its_input_and_a_sound_check_belongs_to_one() {
        let ctx = StateContext::new();
        let mut form = Fixture::new();
        form.set_input(Some("table.mic".into()));
        form.save_settings();
        // The system can list microphones that the installed recorder cannot select.
        let mut probe = recording::probe().recv().unwrap();
        probe.tool = Some(recording::Tool::Arecord);
        form.probe = Some(probe.clone());
        assert!(form.ready_recorder().is_err() && form.sound_lock().is_some());
        let names: Vec<_> = form
            .recorder()
            .1
            .unwrap()
            .into_iter()
            .map(|c| c.1)
            .collect();
        assert_eq!(names, ["System default", "table.mic (unavailable)"]);
        form.set_input(None);
        assert!(form.ready_recorder().is_err() && form.sound_lock().is_none());
        form.save_settings();
        assert_eq!(form.ready_recorder(), Ok(recording::Tool::Arecord));

        let (tx, rx) = mpsc::channel();
        form.sound = Some(SoundCheck::Listening(rx));
        let _ = tx.send(Some(true));
        form.poll(&ctx);
        assert_eq!(form.sound_status(), Some("Heard sound."));
        form.set_input(Some("desk.mic".into()));
        assert_eq!(form.sound_status(), None);
    }
}
