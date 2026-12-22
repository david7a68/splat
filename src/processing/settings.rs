//! Settings for recording and processing: which input, which speech service, which LLM. The
//! choices live in a small file beside the settings file. Keys live in the keyring.
use super::{
    ANTHROPIC_MODEL, ANTHROPIC_URL, AudioPlan, CODEX_MODEL, Config, KeyService,
    OPENAI_SPEECH_MODEL, OPENAI_URL, Provider, Request,
};
use crate::{
    credentials::{KeySlot, Keyring, Secret},
    design::{Acts, Save, Tone},
    recording::{self, Probe},
    state_context::StateContext,
};
use serde_json::{Map, Value};
use splat_campaign::file_batch::{self, Written};
use splat_content::recovery;
use std::{fs, path::PathBuf, sync::mpsc, time::Duration, time::Instant};
use zeroize::Zeroizing;

const FILE: &str = "session-processing.json";
const SLOTS: [KeySlot; 2] = [KeySlot::Speech, KeySlot::Llm];
/// Common services: the name and the address. The last row is a service of the DM's own.
const SPEECH_SERVICES: &[(&str, &str)] = &[
    ("OpenAI", OPENAI_URL),
    ("Groq", "https://api.groq.com/openai/v1"),
    ("whisper.cpp on this computer", "http://localhost:8080/v1"),
    ("Another service", ""),
];
const LLM_SERVICES: &[(&str, &str)] = &[
    ("Codex CLI, GPT-6.1 Sol", ""),
    ("Anthropic", ANTHROPIC_URL),
    ("OpenAI", OPENAI_URL),
    (
        "Google Gemini",
        "https://generativelanguage.googleapis.com/v1beta/openai",
    ),
    ("OpenRouter", "https://openrouter.ai/api/v1"),
    ("Ollama on this computer", "http://localhost:11434/v1"),
    ("Another service", ""),
];

/// One row of a task's service menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ServiceChoice {
    slot: KeySlot,
    at: usize,
}

impl ServiceChoice {
    pub fn menu(slot: KeySlot) -> impl Iterator<Item = (Self, &'static str)> {
        let rows = Self::table(slot).iter().enumerate();
        rows.map(move |(at, (name, _))| (Self { slot, at }, *name))
    }

    fn table(slot: KeySlot) -> &'static [(&'static str, &'static str)] {
        match slot {
            KeySlot::Speech => SPEECH_SERVICES,
            KeySlot::Llm => LLM_SERVICES,
        }
    }

    /// The row of a service, else the last one.
    fn of(slot: KeySlot, (provider, address): (Provider, &str)) -> Self {
        let last = Self::table(slot).len() - 1;
        let rows = (0..last).map(|at| Self { slot, at });
        let is = |row: &Self| (row.provider(), row.address()) == (provider, address);
        { rows }.find(is).unwrap_or(Self { slot, at: last })
    }

    pub fn name(self) -> &'static str {
        Self::table(self.slot)[self.at].0
    }

    fn address(self) -> &'static str {
        Self::table(self.slot)[self.at].1
    }

    fn provider(self) -> Provider {
        match (self.slot, self.at) {
            (KeySlot::Llm, 0) => Provider::CodexCli,
            (KeySlot::Llm, 1) => Provider::Anthropic,
            _ => Provider::OpenAiCompatible,
        }
    }

    fn model(self) -> &'static str {
        match (self.slot, self.at) {
            (KeySlot::Speech, 0) => OPENAI_SPEECH_MODEL,
            (KeySlot::Llm, 0) => CODEX_MODEL,
            (KeySlot::Llm, 1) => ANTHROPIC_MODEL,
            _ => "",
        }
    }

    pub fn custom(self) -> bool {
        self.at + 1 == Self::table(self.slot).len()
    }
}

/// An address without credentials, a query or a fragment.
fn shown_address(address: &str) -> &str {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    address.rsplit('@').next().unwrap_or_default()
}

/// A service's short name, else its address.
fn service_name(slot: KeySlot, provider: Provider, address: &str) -> &str {
    let address = address.trim().trim_end_matches('/');
    let row = ServiceChoice::of(slot, (provider, address));
    if address.is_empty() {
        "this service"
    } else if row.custom() {
        shown_address(address)
    } else {
        row.name()
    }
}

/// `speech key (OpenAI)`.
fn key_name(slot: KeySlot, provider: Provider, address: &str) -> String {
    let task = match slot {
        KeySlot::Speech => "speech",
        KeySlot::Llm => "transcript and summary",
    };
    format!("{task} key ({})", service_name(slot, provider, address))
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

impl Config {
    fn prompt(&self, prompt: Prompt) -> &str {
        match prompt {
            Prompt::Clean => &self.clean_prompt,
            Prompt::Review => &self.review_prompt,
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
    /// It changed outside Splat under the form's own changes: `saved` against `draft`.
    Conflict,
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

/// The form's changes in a local draft. No key goes into it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    had_file: bool,
    conflict: bool,
    before: Config,
    mine: Config,
}

fn fields(config: &Config) -> Map<String, Value> {
    match serde_json::to_value(config) {
        Ok(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

#[derive(Clone, PartialEq)]
enum Errand {
    List,
    Save(KeyService),
    Remove(KeyService),
}

/// The keys of one task. The keyring runs one errand at a time, and answers with its list. It
/// can wait on a locked wallet, so no errand runs on the UI thread.
#[derive(Default)]
struct Keys {
    /// The key in the field, for the service that the form shows.
    typing: Secret,
    /// The field starts anew with each service, so that its history holds no other key.
    revision: u64,
    saved: Vec<KeyService>,
    /// Keys that the keyring does not hold yet. They go when Splat closes.
    held: Vec<(KeyService, Secret)>,
    errand: Option<(Errand, mpsc::Receiver<Result<Vec<KeyService>, String>>)>,
    fault: Option<(Errand, String)>,
}

impl Keys {
    fn clear(&mut self) {
        self.typing = Secret::default();
        self.revision += 1;
    }

    fn pasted(&self) -> bool {
        !self.typing.trim().is_empty()
    }

    fn run(&mut self, ctx: &StateContext, vault: &Keyring, slot: KeySlot, errand: Errand) {
        let (vault, job, held) = (vault.clone(), errand.clone(), self.held.clone());
        let reply = ctx.background(move || {
            match &job {
                Errand::List => {}
                Errand::Save(service) => {
                    for (_, secret) in held.iter().filter(|(owner, _)| owner == service) {
                        vault.save(service, secret)?;
                    }
                }
                Errand::Remove(service) => vault.forget(service)?,
            }
            vault.list(slot)
        });
        (self.errand, self.fault) = (Some((errand, reply)), None);
    }

    fn poll(&mut self) {
        let Some((_, reply)) = &self.errand else {
            return;
        };
        let result = match reply.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            result => result.unwrap_or(Err("The keyring stopped responding.".into())),
        };
        match (result, self.errand.take()) {
            (Ok(saved), errand) => {
                self.saved = saved;
                if let Some((Errand::Save(service), _)) = errand {
                    self.held.retain(|(owner, _)| *owner != service);
                }
            }
            (Err(error), errand) => self.fault = errand.map(|(errand, _)| (errand, error)),
        }
    }

    fn held(&self, service: &KeyService) -> Option<&Secret> {
        let mut held = self.held.iter();
        Some(&held.find(|(owner, _)| owner == service)?.1)
    }

    fn has(&self, service: &KeyService) -> bool {
        self.held(service).is_some() || self.saved.contains(service)
    }

    /// A key that is going, or that could not go, is never sent.
    fn usable(&self, service: &KeyService) -> bool {
        let removal = Errand::Remove(service.clone());
        let running = self.errand.as_ref().map(|(errand, _)| errand);
        let failed = self.fault.as_ref().map(|(errand, _)| errand);
        self.has(service) && running != Some(&removal) && failed != Some(&removal)
    }

    /// The words of an errand for the whole list, or for this key.
    fn doing(&self, key: Option<&KeyService>) -> Option<&'static str> {
        match &self.errand.as_ref()?.0 {
            Errand::List => Some("Checking saved keys…"),
            Errand::Save(owner) => (key == Some(owner)).then_some("Saving the key…"),
            Errand::Remove(owner) => (key == Some(owner)).then_some("Removing the key…"),
        }
    }

    fn fault(&self, service: &KeyService) -> Option<String> {
        let (error, rest) = match &self.fault {
            Some((Errand::Remove(owner), error)) if owner == service => (
                error.as_str(),
                "The key may still be saved. Try removing it again.",
            ),
            Some((Errand::Save(owner), error)) if owner == service => (error.as_str(), HELD),
            _ if self.held(service).is_some() && self.errand.is_none() => ("", HELD),
            _ => return None,
        };
        Some(format!("{error} {rest}").trim_start().to_owned())
    }
}

const WAIT: &str = "Wait for the previous key change to finish.";
const HELD: &str = "Splat keeps this key until it closes. An older key may still be saved.";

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
    focus: Option<RecordingDestination>,
    /// A recording is live, so a new input cannot apply to it.
    pub recording_now: bool,
    probe: Option<Probe>,
    probing: Option<mpsc::Receiver<Probe>>,
    probed: Option<Instant>,
    sound: Option<SoundCheck>,
    codex_found: bool,
    ctx: StateContext,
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
            self.ctx = ctx.clone();
            let test = cfg!(any(test, feature = "test-support"));
            if !test {
                self.path = directories::ProjectDirs::from("", "", "splat")
                    .map(|dirs| dirs.config_dir().join(FILE));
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
        let old = std::mem::replace(&mut self.draft, draft);
        for prompt in [Prompt::Clean, Prompt::Review] {
            if old.prompt(prompt) != self.prompt(prompt) {
                self.acts.changed(prompt as usize);
            }
        }
        self.acts.changed(FORM);
        self.just_saved = false;
        if self.draft == self.saved && self.file == FileState::Conflict {
            self.file = FileState::InStep;
        }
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
        self.draft.prompt(prompt)
    }

    pub fn prompt_changed(&self, prompt: Prompt) -> bool {
        self.prompt(prompt) != Config::default().prompt(prompt)
    }

    pub fn set_prompt(&mut self, prompt: Prompt, words: &str) {
        self.edit(|draft| match prompt {
            Prompt::Clean => draft.clean_prompt = words.to_owned(),
            Prompt::Review => draft.review_prompt = words.to_owned(),
        });
    }

    /// Splat's own instructions come back in the form, with Undo of the DM's words.
    pub fn reset_prompt(&mut self, prompt: Prompt) {
        let words = self.prompt(prompt).to_owned();
        let pass = ["first", "second"][prompt as usize];
        self.set_prompt(prompt, Config::default().prompt(prompt));
        self.acts.done(
            prompt as usize,
            format!("{} pass instructions are Splat’s own again.", capital(pass)),
            format!("Undo change to {pass} pass instructions"),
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
        ServiceChoice::of(slot, self.draft.service(slot))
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
            ServiceEdit::Service(choice) if *choice == self.selected_service(choice.slot) => None,
            ServiceEdit::Service(choice) => Some(choice.slot),
            ServiceEdit::Text(Setting::SpeechUrl, _) => Some(KeySlot::Speech),
            ServiceEdit::Text(Setting::LlmUrl, _) => Some(KeySlot::Llm),
            ServiceEdit::Text(..) => None,
        };
        if let Some(slot) = slot.filter(|slot| self.pasted_key(*slot)) {
            return Some((slot, change));
        }
        self.apply_service(change);
        None
    }

    /// The saved service comes back with its own address and model.
    pub fn apply_service(&mut self, change: ServiceEdit) {
        let saved = self.saved.clone();
        match change {
            ServiceEdit::Text(setting, words) => self.edit(|draft| match setting {
                Setting::SpeechUrl => draft.speech_url = words,
                Setting::SpeechModel => draft.speech_model = words,
                Setting::LlmUrl => draft.llm_url = words,
                Setting::LlmModel => draft.llm_model = words,
            }),
            ServiceEdit::Service(chosen) if chosen == self.selected_service(chosen.slot) => {}
            ServiceEdit::Service(chosen) => {
                let back = chosen == ServiceChoice::of(chosen.slot, saved.service(chosen.slot));
                let own = |saved: String, own: &str| if back { saved } else { own.to_owned() };
                self.edit(|draft| match chosen.slot {
                    KeySlot::Speech => {
                        draft.speech_url = own(saved.speech_url, chosen.address());
                        draft.speech_model = own(saved.speech_model, chosen.model());
                    }
                    KeySlot::Llm => {
                        draft.provider = chosen.provider();
                        draft.llm_url = own(saved.llm_url, chosen.address());
                        draft.llm_model = own(saved.llm_model, chosen.model());
                    }
                });
            }
        }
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
        let any = |is: fn(&Keys, &KeyService) -> bool| {
            let shown = |slot| Some((&self.keys[slot as usize], self.draft.key_service(slot)?));
            let mut shown = SLOTS.into_iter().filter_map(shown);
            self.just_saved && shown.any(|(keys, service)| is(keys, &service))
        };
        let waits = self.key_wait().or(match self.file {
            FileState::Unreadable(_) => Some("Read the settings file again, or replace it, first."),
            FileState::Gone => Some("Make the settings file again first."),
            _ => None,
        });
        Save {
            changed: self.settings_unsaved(),
            waits: waits.map(Into::into),
            conflict: self.file == FileState::Conflict,
            failed: self.save_error.is_some() || any(|keys, key| keys.fault(key).is_some()),
            saved: self.just_saved && !any(|keys, key| keys.held(key).is_some()),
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
        let pasted = SLOTS.into_iter().filter(|slot| self.pasted_key(*slot));
        let replaced = pasted.filter_map(|slot| self.shown_key(slot));
        let keys: Vec<_> = replaced.map(|service| self.key_row(&service)).collect();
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
        if !self.write_file(repair) {
            return;
        }
        self.saved = self.draft.clone();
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

    /// Writes only over the bytes that Splat read. An outside edit that changed nothing of the
    /// form gets one more try.
    fn write_file(&mut self, repair: bool) -> bool {
        let Some(path) = self.path.clone() else {
            return true;
        };
        for _ in 0..2 {
            // A field that Splat does not know stays.
            let seen = self.seen.as_deref();
            let mut object: Map<String, Value> = seen
                .and_then(|bytes| serde_json::from_slice(bytes).ok())
                .unwrap_or_default();
            object.extend(fields(&self.draft));
            let bytes = serde_json::to_vec_pretty(&object).unwrap_or_default();
            match file_batch::write(&path, seen, &bytes) {
                Written::Done(()) => {
                    (self.seen, self.file) = (Some(bytes), FileState::InStep);
                    return true;
                }
                Written::Refused(reason) if reason.changed() => {
                    self.read_file();
                    if self.file != FileState::InStep {
                        return false;
                    }
                    if repair {
                        break;
                    }
                }
                outcome => {
                    self.save_error = outcome.words(&path);
                    return false;
                }
            }
        }
        self.save_error = Some("The settings file changed again. Check it and try again.".into());
        false
    }

    /// The form follows a file that changed, unless it has changes of its own. Then the DM
    /// chooses a version.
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
        let had_file = std::mem::replace(&mut self.seen, bytes).is_some();
        let file = match &self.seen {
            None if had_file => {
                self.file = FileState::Gone;
                return;
            }
            None => Config::default(),
            Some(bytes) => match serde_json::from_slice(bytes) {
                Ok(file) => file,
                Err(_) => {
                    self.file = FileState::Unreadable(format!("{FILE} could not be read."));
                    return;
                }
            },
        };
        let same = file == self.saved || file == self.draft;
        let follow = !self.settings_unsaved();
        self.saved = file;
        self.file = FileState::InStep;
        if follow {
            self.set_draft(self.saved.clone());
        } else if !same {
            self.file = FileState::Conflict;
        }
    }

    /// Keeps the form's changes through a close or a crash.
    pub fn recover(&mut self, drafts: &mut recovery::Drafts) {
        if !self.started {
            return;
        }
        let (claim, kept) = drafts.claim::<Kept>(&self.recovery, recovery::Kind::RECORDING);
        if let Some(kept) = kept {
            self.set_draft(kept.mine);
            if self.file == FileState::InStep && self.settings_draft() {
                if kept.had_file && self.seen.is_none() {
                    self.file = FileState::Gone;
                } else if kept.conflict || kept.before != self.saved {
                    self.file = FileState::Conflict;
                }
            }
        }
        claim.changes(drafts, self.settings_draft(), || Kept {
            had_file: self.seen.is_some() || self.file == FileState::Gone,
            conflict: self.file == FileState::Conflict,
            before: self.saved.clone(),
            mine: self.draft.clone(),
        });
    }

    pub fn file_choice(&mut self, press: Press) {
        match (press, &self.file) {
            (Press::ReadAgain, FileState::Unreadable(_)) => self.read_file(),
            (Press::Replace, FileState::Unreadable(_)) | (Press::MakeAgain, FileState::Gone) => {
                self.save_form(true);
            }
            (Press::KeepMine, FileState::Conflict) => self.file = FileState::InStep,
            (Press::UseFile, FileState::Conflict) => {
                self.file = FileState::InStep;
                self.set_draft(self.saved.clone());
            }
            _ => {}
        }
    }

    /// Both versions of the settings that differ: a title, the form's words, the file's words.
    pub fn comparison(&self) -> Option<(String, [String; 2])> {
        if self.file != FileState::Conflict {
            return None;
        }
        let forms = [&self.draft, &self.saved].map(fields);
        let differ = |field: &&String| forms[0][*field] != forms[1][*field];
        let differ: Vec<_> = forms[0].keys().filter(differ).collect();
        let sides = forms.each_ref().map(|form| {
            let words = differ.iter().map(|field| {
                let words = form[*field].as_str().unwrap_or("nothing");
                match differ.len() {
                    1 => words.to_owned(),
                    _ => format!("{}\n{words}", field.replace('_', " ")),
                }
            });
            words.collect::<Vec<_>>().join("\n\n")
        });
        Some(("Recording settings".into(), sides))
    }

    /// The lines under the form.
    pub fn notes(&self) -> Vec<Note> {
        let file: Option<Note> = match &self.file {
            FileState::InStep => None,
            FileState::Unreadable(why) => Some((
                Tone::Error,
                format!("{why} Splat keeps it, and Save waits. Fix it and read it again, or replace it with these settings."),
                &[
                    ("Read it again", Press::ReadAgain),
                    ("Replace it with these settings", Press::Replace),
                ],
            )),
            FileState::Gone => Some((
                Tone::Error,
                format!("{FILE} is gone. Save waits until you make it again with these settings."),
                &[("Make it again", Press::MakeAgain)],
            )),
            FileState::Conflict => Some((
                Tone::Warning,
                "The settings file changed outside Splat while you had changes here. Choose whose words stay.".into(),
                &[
                    ("Compare changes", Press::Compare),
                    ("Keep mine", Press::KeepMine),
                    ("Use the file’s words", Press::UseFile),
                ],
            )),
        };
        let mut notes = Vec::from_iter(file);
        let mut note = |tone, words: String| notes.push((tone, words, &[]));
        if let Some(error) = &self.save_error {
            let keys = if self.pasted_keys() {
                " No keys changed."
            } else {
                ""
            };
            note(
                Tone::Error,
                format!("These settings were not saved. {error}{keys}"),
            );
        }
        if self.recording_now && self.tool().is_some_and(recording::Tool::can_choose_input) {
            let words =
                "A new input applies to the next recording. Stop and record again to use it.";
            note(Tone::Info, words.into());
        }
        let changed = |slot| self.draft.service(slot) != self.saved.service(slot);
        if SLOTS.into_iter().any(changed) {
            note(
                Tone::Info,
                "Select Save settings to switch services.".into(),
            );
        } else if let Some(SettingsLink { words, key }) = self.problem(AudioPlan::All) {
            let place = match key.map(|key| key.slot) {
                Some(KeySlot::Speech) => " under Speech service to transcribe audio",
                Some(KeySlot::Llm) => " under Transcript and summary",
                None => "",
            };
            let words = words.trim_end_matches('.').replace(" in Settings", place);
            note(Tone::Info, format!("{words}."));
        }
        notes
    }
}

/// The keys, each for one service only.
impl ProcessingSettings {
    fn run_errand(&mut self, slot: KeySlot, errand: Errand) {
        self.keys[slot as usize].run(&self.ctx, &self.vault, slot, errand);
    }

    pub fn check_keys(&mut self, slot: KeySlot) {
        self.run_errand(slot, Errand::List);
    }

    fn usable_key(&self, slot: KeySlot) -> Option<KeyService> {
        let service = self.saved.key_service(slot)?;
        self.keys[slot as usize].usable(&service).then_some(service)
    }

    pub fn has_key(&self, slot: KeySlot) -> bool {
        self.usable_key(slot).is_some()
    }

    /// The form's service, when Splat has a key for it.
    fn shown_key(&self, slot: KeySlot) -> Option<KeyService> {
        let service = self.draft.key_service(slot)?;
        self.keys[slot as usize].has(&service).then_some(service)
    }

    fn save_key(&mut self, service: KeyService, secret: Secret) {
        let slot = service.slot;
        let held = &mut self.keys[slot as usize].held;
        held.retain(|(owner, _)| *owner != service);
        held.push((service.clone(), secret));
        self.run_errand(slot, Errand::Save(service));
    }

    /// Why a pasted key cannot be saved now.
    fn key_wait(&self) -> Option<&'static str> {
        let mut pasted = SLOTS.into_iter().filter(|slot| self.pasted_key(*slot));
        pasted.find_map(|slot| {
            let keys = &self.keys[slot as usize];
            match (&keys.errand, &keys.fault) {
                _ if self.draft.key_service(slot).is_none() => {
                    Some("Enter a valid service address before saving a key.")
                }
                (Some(_), _) => Some(WAIT),
                (_, Some((Errand::List, _))) => {
                    Some("Check the saved keys again before saving a new key.")
                }
                _ => None,
            }
        })
    }

    fn key_row(&self, service: &KeyService) -> KeyRow {
        let KeyService {
            slot,
            provider,
            address,
        } = service;
        let api = match provider {
            Provider::Anthropic => "Anthropic",
            _ => "OpenAI-compatible service",
        };
        let name = key_name(*slot, *provider, address);
        let keys = &self.keys[*slot as usize];
        let doing = keys.doing(Some(service));
        KeyRow {
            service: service.clone(),
            name: capital(&name),
            remove: format!("Remove {name}"),
            detail: format!("{api} · {}", shown_address(address)),
            temporary: keys.held(service).is_some() && doing.is_none(),
            pending: doing.or(keys.errand.is_some().then_some(WAIT)),
            error: keys.fault(service),
        }
    }

    /// The keys that the form's own fields do not show.
    pub fn other_keys(&self) -> Vec<KeyRow> {
        let shown = SLOTS.map(|slot| self.draft.key_service(slot));
        let mut rows = Vec::new();
        for keys in &self.keys {
            let held = keys.held.iter().map(|(service, _)| service);
            let saved = keys
                .saved
                .iter()
                .filter(|service| keys.held(service).is_none());
            let other = saved
                .chain(held)
                .filter(|key| !shown.iter().flatten().any(|s| s == *key));
            rows.extend(other.map(|service| self.key_row(service)));
        }
        rows
    }

    /// The list of saved keys: `Some(Ok)` while Splat checks it, `Some(Err)` when it failed.
    pub fn listing(&self, slot: KeySlot) -> Option<Result<&'static str, &str>> {
        let keys = &self.keys[slot as usize];
        match (&keys.errand, &keys.fault) {
            (Some((Errand::List, _)), _) => keys.doing(None).map(Ok),
            (_, Some((Errand::List, error))) => Some(Err(error)),
            _ => None,
        }
    }

    pub fn key_view(&self, slot: KeySlot) -> KeyView {
        let keys = &self.keys[slot as usize];
        let key = self.shown_key(slot);
        let row = key.as_ref().map(|key| self.key_row(key));
        let (provider, address) = self.draft.service(slot);
        let other = match (keys.saved.as_slice(), keys.held.as_slice()) {
            ([only], []) | ([], [(only, _)]) => Some(only),
            _ => None,
        };
        let other = other.filter(|_| key.is_none() && !keys.pasted() && !super::is_local(address));
        let failed = self.listing(slot).and_then(Result::err);
        let held = row.as_ref().is_some_and(|row| row.temporary);
        let fits = key.as_ref().is_some_and(|key| keys.usable(key));
        KeyView {
            typing: keys.typing.to_string(),
            revision: keys.revision,
            saved: fits && key.as_ref().is_some_and(|key| keys.held(key).is_none()),
            fits,
            retry: failed.is_some() || held && !keys.pasted(),
            pending: keys.doing(key.as_ref()),
            for_another: other.map(|key| {
                format!(
                    "This key is for {}, so Splat will not send it to {}.",
                    service_name(slot, key.provider, &key.address),
                    service_name(slot, provider, address)
                )
            }),
            fault: failed
                .map(str::to_owned)
                .or_else(|| row.as_ref()?.error.clone()),
            remove: row.filter(|_| keys.errand.is_none()),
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
        if matches!(self.listing(slot), Some(Err(_))) {
            self.check_keys(slot);
        } else if let Some(key) = self.shown_key(slot) {
            self.save_again(&self.key_row(&key));
        }
    }

    pub fn save_again(&mut self, row: &KeyRow) {
        let slot = row.service.slot;
        let keys = &self.keys[slot as usize];
        if keys.errand.is_none() && keys.held(&row.service).is_some() {
            self.run_errand(slot, Errand::Save(row.service.clone()));
        }
    }

    /// Forgets a held key and shows the saved one under it, else removes the saved key.
    pub fn remove_key(&mut self, row: &KeyRow) {
        let keys = &mut self.keys[row.service.slot as usize];
        if keys.errand.is_some() {
            return;
        }
        if keys.held(&row.service).is_some() {
            keys.held.retain(|(owner, _)| *owner != row.service);
            keys.fault = None;
        } else if keys.has(&row.service) {
            self.run_errand(row.service.slot, Errand::Remove(row.service.clone()));
        }
    }

    /// A key that only this window holds: the DM must know before the window closes.
    pub fn key_close_warning(&self) -> Option<String> {
        let changing = |keys: &Keys| !matches!(keys.errand, None | Some((Errand::List, _)));
        if self.keys.iter().any(changing) {
            return Some("Closing now may interrupt saving or removing an API key.".into());
        }
        let mut names = Vec::new();
        for slot in SLOTS {
            let keys = &self.keys[slot as usize];
            let typed = keys.pasted().then(|| self.draft.service(slot));
            let held = keys.held.iter();
            let held = held.map(|(service, _)| (service.provider, service.address.as_str()));
            names.extend(
                typed
                    .into_iter()
                    .chain(held)
                    .map(|(p, a)| capital(&key_name(slot, p, a))),
            );
        }
        names.dedup();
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
        let words = match service_name(slot, provider, address) {
            "OpenAI" => "Save an OpenAI key in Settings".to_owned(),
            name => format!("Save a key for {name} in Settings"),
        };
        let key = self.saved.key_service(slot);
        Some(SettingsLink { words, key })
    }

    /// Takes the keys of the saved services now, and reads them on the worker.
    pub(crate) fn key_loader(
        &self,
        plan: AudioPlan,
    ) -> impl FnOnce(&mut Request) -> Result<(), String> + Send + 'static + use<> {
        let vault = self.vault.clone();
        let source = |slot| {
            let service = self.usable_key(slot)?;
            let held = self.keys[slot as usize].held(&service).cloned();
            Some((service, held))
        };
        let speech = plan
            .sends_audio()
            .then(|| source(KeySlot::Speech))
            .flatten();
        let llm = source(KeySlot::Llm);
        move |request| {
            let load = |key: Option<(KeyService, Option<Secret>)>| match key {
                None | Some((_, Some(_))) => Ok(key.and_then(|(_, held)| held)),
                Some((service, None)) => {
                    let gone = "The saved key changed. Check the service and key in Settings.";
                    vault.load(&service)?.map(Some).ok_or(gone.to_owned())
                }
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
        let name = service_name(slot, wanted.provider, &wanted.address);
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
        self.saved.clean_prompt = theirs.to_owned();
        self.file = FileState::Conflict;
    }

    pub fn simulate_failed_key_save(&mut self, slot: KeySlot) {
        let service = self.draft.key_service(slot).expect("service with a key");
        let keys = &mut self.keys[slot as usize];
        let secret = Zeroizing::new("failed-key-fixture".into());
        keys.held.push((service.clone(), secret));
        keys.fault = Some((Errand::Save(service), "Locked.".into()));
    }

    /// Both keys saved for the services in use.
    pub fn simulate_keys(&mut self) {
        for slot in SLOTS {
            if let Some(service) = self.saved.key_service(slot) {
                self.vault.save(&service, "fixture").expect("fixture key");
                let keys = &mut self.keys[slot as usize];
                (keys.errand, keys.fault) = (None, None);
                keys.saved.push(service);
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

        fn undo(&mut self, object: impl ToString) {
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
            while self.keys.iter().any(|keys| keys.errand.is_some()) {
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
        form.undo(Prompt::Clean as usize);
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

        // Changes on both sides wait for the DM's choice.
        form.save_settings();
        assert_eq!(form.on_disk()["llm_model"], "edited outside");
        assert_eq!(form.setting(SpeechModel), "mine");
        form.file_choice(Press::KeepMine);
        // A field that Splat does not know stays, and asks nothing.
        form.outside("later_setting", 7);
        form.save_settings();
        let file = form.on_disk();
        assert_eq!(file["speech_model"], "mine");
        assert_eq!(file["later_setting"], 7);

        // The choice waits also after a crash.
        form.set(SpeechModel, "mine again");
        form.recover(&mut drafts);
        form.outside("speech_model", "theirs");
        for _ in 0..2 {
            drafts.restart();
            form.settings = opened(&form.path);
            form.recover(&mut drafts);
            form.save_settings();
            assert_eq!(form.on_disk()["speech_model"], "theirs");
            assert_eq!(form.comparison().unwrap().1, ["mine again", "theirs"]);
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

            // An outside edit of the service: the pasted key goes only with its own.
            form.paste(slot, "fourth");
            let field = ["speech_url", "llm_url"][slot as usize];
            form.outside(field, "https://other.example");
            form.save_settings();
            let agreed = form.take_replacement().unwrap();
            form.confirm_replacement(&agreed);
            assert_eq!(form.key_view(slot).typing, "fourth");
            assert!(form.comparison().is_some() && form.sent(slot).is_none());
            form.file_choice(Press::UseFile);
            assert!(form.key_view(slot).typing.is_empty());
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
        form.set(Setting::SpeechModel, "my model");
        form.save_settings();
        form.choose_service(Speech, "Groq");
        form.choose_service(Speech, "OpenAI");
        assert_eq!(form.setting(Setting::SpeechModel), "my model");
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
