//! Settings for recording and processing: which input, which speech service, which LLM. The
//! choices live in a small file beside the settings file. Keys live in the keyring.
use super::{
    ANTHROPIC_MODEL, ANTHROPIC_URL, AudioPlan, CODEX_MODEL, Config, KeyService,
    OPENAI_SPEECH_MODEL, OPENAI_URL,
    Provider::{self, Anthropic, CodexCli, OpenAiCompatible as Open},
    Request,
};
use crate::{
    credentials::{KeySlot, Keyring, Secret},
    design::{Acts, Save, Tone},
    recording::{self, Probe},
    state_context::StateContext,
};
use serde_json::{Map, Value};
use splat_campaign::{file_batch, history};
use splat_content::{content::stat_blocks::capital, recovery};
use std::{collections::HashMap, fs, path::PathBuf, sync::mpsc, time::Duration, time::Instant};
use zeroize::Zeroizing;

const FILE: &str = "session-processing.json";
const SLOTS: [KeySlot; 2] = [KeySlot::Speech, KeySlot::Llm];
/// Provider, address and model. The three go together: one alone would name another service.
type Service<'a> = (Provider, &'a str, &'a str);
type Row = (&'static str, Provider, &'static str, &'static str);
const SPEECH_SERVICES: &[Row] = &[
    ("OpenAI", Open, OPENAI_URL, OPENAI_SPEECH_MODEL),
    ("Groq", Open, "https://api.groq.com/openai/v1", ""),
    ("whisper.cpp on this computer", Open, WHISPER_URL, ""),
    ("Another service", Open, "", ""),
];
const WHISPER_URL: &str = "http://localhost:8080/v1";
const LLM_SERVICES: &[Row] = &[
    ("Codex CLI, GPT-6.1 Sol", CodexCli, "", CODEX_MODEL),
    ("Anthropic", Anthropic, ANTHROPIC_URL, ANTHROPIC_MODEL),
    ("OpenAI", Open, OPENAI_URL, ""),
    ("Google Gemini", Open, GEMINI_URL, ""),
    ("OpenRouter", Open, "https://openrouter.ai/api/v1", ""),
    ("Ollama on this computer", Open, OLLAMA_URL, ""),
    ("Another service", Open, "", ""),
];
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const OLLAMA_URL: &str = "http://localhost:11434/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ServiceChoice {
    slot: KeySlot,
    at: usize,
}

impl ServiceChoice {
    pub fn menu(slot: KeySlot) -> impl Iterator<Item = (Self, &'static str)> {
        let rows = Self::table(slot).iter().enumerate();
        rows.map(move |(at, (name, ..))| (Self { slot, at }, *name))
    }

    fn table(slot: KeySlot) -> &'static [Row] {
        match slot {
            KeySlot::Speech => SPEECH_SERVICES,
            KeySlot::Llm => LLM_SERVICES,
        }
    }

    fn of(slot: KeySlot, (provider, address): (Provider, &str)) -> Self {
        let last = Self::table(slot).len() - 1;
        let rows = (0..last).map(|at| Self { slot, at });
        let is = |row: &Self| matches!(row.service(), (p, a, _) if (p, a) == (provider, address));
        { rows }.find(is).unwrap_or(Self { slot, at: last })
    }

    pub fn name(self) -> &'static str {
        Self::table(self.slot)[self.at].0
    }

    fn service(self) -> Service<'static> {
        let (_, provider, address, model) = Self::table(self.slot)[self.at];
        (provider, address, model)
    }

    pub fn custom(self) -> bool {
        self.at + 1 == Self::table(self.slot).len()
    }
}

fn shown_address(address: &str) -> &str {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    address.rsplit('@').next().unwrap_or_default()
}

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

fn key_name(slot: KeySlot, provider: Provider, address: &str) -> String {
    let task = match slot {
        KeySlot::Speech => "speech",
        KeySlot::Llm => "transcript and summary",
    };
    format!("{task} key ({})", service_name(slot, provider, address))
}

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
    pub(super) fn setting(&self, setting: Setting) -> &str {
        match setting {
            Setting::SpeechUrl => &self.speech_url,
            Setting::SpeechModel => &self.speech_model,
            Setting::LlmUrl => &self.llm_url,
            Setting::LlmModel => &self.llm_model,
        }
    }

    fn prompt(&self, prompt: Prompt) -> &str {
        match prompt {
            Prompt::Clean => &self.clean_prompt,
            Prompt::Review => &self.review_prompt,
        }
    }

    fn choose(&mut self, slot: KeySlot, (provider, address, model): Service<'_>) {
        let (address, model) = (address.to_owned(), model.to_owned());
        match slot {
            KeySlot::Speech => (self.speech_url, self.speech_model) = (address, model),
            KeySlot::Llm => {
                (self.provider, self.llm_url, self.llm_model) = (provider, address, model);
            }
        }
    }

    fn chosen(&self, slot: KeySlot) -> Service<'_> {
        let (provider, address) = self.service(slot);
        let model = [&self.speech_model, &self.llm_model][slot as usize];
        (provider, address, model)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
enum FileState {
    #[default]
    InStep,
    Unreadable(String),
    Gone,
    /// It changed outside Splat under the form's own changes: `saved` against `draft`.
    Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    ReadAgain,
    Replace,
    MakeAgain,
    Compare,
    KeepMine,
    UseFile,
}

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

#[derive(Clone)]
enum Errand {
    List,
    Save(KeyService),
    Remove(KeyService),
}

/// All that Splat knows of the key of one service at one address.
struct Key {
    service: KeyService,
    saved: Saved,
    /// Not in the keyring yet, and why. It goes when Splat closes.
    held: Option<(Secret, String)>,
}

#[derive(PartialEq)]
enum Saved {
    No,
    Yes,
    /// It is going, or could not go, and why. Splat never sends it.
    Unwanted(String),
}

impl Key {
    fn usable(&self) -> bool {
        self.held.is_some() || self.saved == Saved::Yes
    }

    fn secret(&self) -> Option<Secret> {
        Some(self.held.as_ref()?.0.clone())
    }
}

type Reply = mpsc::Receiver<Result<Vec<KeyService>, String>>;
/// The name of each input, and its words.
type InputMenu = Vec<(Option<String>, String)>;

/// The keyring can wait on a locked wallet, so no errand runs on the UI thread.
#[derive(Default)]
struct Keys {
    typing: Secret,
    /// The field starts anew with each service, so that its history holds no other key.
    revision: u64,
    known: Vec<Key>,
    errand: Option<(Errand, Reply)>,
    list_fault: Option<String>,
}

impl Keys {
    fn clear(&mut self) {
        self.typing = Secret::default();
        self.revision += 1;
    }

    fn pasted(&self) -> bool {
        !self.typing.trim().is_empty()
    }

    fn key(&self, service: &KeyService) -> Option<&Key> {
        self.known.iter().find(|key| key.service == *service)
    }

    fn entry(&mut self, service: &KeyService) -> &mut Key {
        let at = self.known.iter().position(|key| key.service == *service);
        if at.is_none() {
            self.known.push(Key {
                service: service.clone(),
                saved: Saved::No,
                held: None,
            });
        }
        let at = at.unwrap_or(self.known.len() - 1);
        &mut self.known[at]
    }

    fn run(&mut self, ctx: &StateContext, vault: &Keyring, slot: KeySlot, errand: Errand) {
        let (vault, job) = (vault.clone(), errand.clone());
        let secret = match &errand {
            Errand::Save(service) => self.key(service).and_then(Key::secret),
            _ => None,
        };
        let reply = ctx.background(move || {
            match (&job, secret) {
                (Errand::Save(service), Some(secret)) => vault.save(service, &secret)?,
                (Errand::Remove(service), _) => vault.forget(service)?,
                _ => {}
            }
            vault.list(slot)
        });
        self.errand = Some((errand, reply));
    }

    fn poll(&mut self) {
        let Some((errand, reply)) = self.errand.take() else {
            return;
        };
        let result = match reply.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                self.errand = Some((errand, reply));
                return;
            }
            result => result.unwrap_or(Err("The keyring stopped responding.".into())),
        };
        match (errand, result) {
            (errand, Ok(names)) => {
                self.list_fault = None;
                if let Errand::Save(service) = errand {
                    let key = self.entry(&service);
                    (key.held, key.saved) = (None, Saved::No);
                }
                for service in &names {
                    self.entry(service);
                }
                for key in &mut self.known {
                    if !names.contains(&key.service) {
                        key.saved = Saved::No;
                    } else if key.saved == Saved::No {
                        key.saved = Saved::Yes;
                    }
                }
                self.drop_unknown();
            }
            (Errand::List, Err(error)) => self.list_fault = Some(error),
            (Errand::Save(service), Err(error)) => {
                if let Some((_, why)) = &mut self.entry(&service).held {
                    *why = error;
                }
            }
            (Errand::Remove(service), Err(error)) => {
                self.entry(&service).saved = Saved::Unwanted(error);
            }
        }
    }

    fn drop_unknown(&mut self) {
        let known = |key: &Key| key.held.is_some() || key.saved != Saved::No;
        self.known.retain(known);
    }

    fn doing(&self, key: Option<&KeyService>) -> Option<&'static str> {
        match &self.errand.as_ref()?.0 {
            Errand::List => Some("Checking saved keys…"),
            Errand::Save(owner) => (key == Some(owner)).then_some("Saving the key…"),
            Errand::Remove(owner) => (key == Some(owner)).then_some("Removing the key…"),
        }
    }

    fn fault(&self, key: &Key) -> Option<String> {
        let (why, rest) = match (&key.held, &key.saved) {
            _ if self.errand.is_some() => return None,
            (Some((_, why)), _) => (why, HELD),
            (_, Saved::Unwanted(why)) => (why, UNWANTED),
            _ => return None,
        };
        Some(format!("{why} {rest}"))
    }
}

const HELD: &str = "Splat keeps this key until it closes. An older key may still be saved.";
const UNWANTED: &str = "The key may still be saved. Try removing it again.";
const WAIT: &str = "Wait for the previous key change to finish.";

#[derive(Clone)]
pub struct KeyRow {
    service: KeyService,
    pub name: String,
    pub remove: String,
    pub detail: String,
    pub temporary: bool,
    pub pending: Option<&'static str>,
    pub error: Option<String>,
}

pub struct KeyView {
    pub typing: String,
    pub revision: u64,
    pub saved: bool,
    pub fits: bool,
    /// The service needs a key, and none is saved or pasted.
    pub needed: bool,
    pub remove: Option<KeyRow>,
    pub retry: bool,
    pub pending: Option<&'static str>,
    pub for_another: Option<String>,
    pub fault: Option<String>,
}

/// What the DM must agree to first.
pub enum Question {
    Discard,
    Replace { keys: Vec<KeyRow>, repair: bool },
    ChangeService(KeySlot, ServiceEdit),
    Remove(KeyRow),
}

pub enum ServiceEdit {
    Service(ServiceChoice),
    Text(Setting, String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct SettingsLink {
    pub words: String,
    repair: Repair,
}

#[derive(Clone, PartialEq, Eq)]
enum Repair {
    Key(KeyService),
    Field(Setting),
    Service(KeySlot),
}

pub enum ServiceFocus {
    Choice,
    Field(Setting),
    Key,
    Mismatch(String),
}

/// Sessions supplies the recording. Settings pairs the saved services with their own keys.
pub struct SessionInput {
    pub campaign: Option<splat_campaign::campaign::CampaignFiles>,
    pub recording: PathBuf,
    pub context: String,
    pub speech_hint: String,
    pub replace: Option<super::Replace>,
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
    seen: Option<Vec<u8>>,
    file: FileState,
    saved: Config,
    draft: Config,
    /// The draft as the DM left each other service, until a save or a discard.
    left: HashMap<ServiceChoice, Config>,
    recovery: recovery::Editor,
    just_saved: bool,
    save_error: Option<String>,
    pub acts: Acts<Self>,
    focus: Option<RecordingDestination>,
    pub recording_now: bool,
    probe: Option<Probe>,
    probing: Option<mpsc::Receiver<Probe>>,
    probed: Option<Instant>,
    sound: Option<SoundCheck>,
    codex_found: bool,
    ctx: StateContext,
    vault: Keyring,
    keys: [Keys; 2],
    pub question: Option<Question>,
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

    pub fn can_choose_input(&self) -> bool {
        self.tool().is_some_and(recording::Tool::can_choose_input)
    }

    fn inputs(&self) -> &[recording::Input] {
        let probe = self.probe.as_ref().filter(|_| self.can_choose_input());
        probe.map_or(&[], |probe| &probe.inputs)
    }

    fn missing(&self, chosen: Option<&str>) -> bool {
        chosen.is_some_and(|name| self.inputs().iter().all(|input| input.name != name))
    }

    /// A recording waits for its input, and never moves to another microphone.
    pub fn input_missing(&self) -> bool {
        self.missing(self.saved.input.as_deref())
    }

    pub fn ready_recorder(&self) -> Result<recording::Tool, &'static str> {
        if self.probing() {
            return Err("Looking for a recorder.");
        }
        let tool = self.tool().ok_or("No recorder found. See Settings.")?;
        if self.input_missing() {
            return Err("The input chosen in Settings is unavailable.");
        }
        Ok(tool)
    }

    pub fn recording_input_label(&self) -> &str {
        let Some(name) = self.saved.input.as_deref() else {
            return "System default";
        };
        let mut known = self.probe.iter().flat_map(|probe| &probe.inputs);
        known
            .find(|input| input.name == name)
            .map_or(name, |input| &input.description)
    }

    pub fn recorder(&self) -> (String, Option<InputMenu>) {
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
            Some(if self.can_choose_input() {
                "Stop recording to check or switch inputs. A new input applies to the next recording."
            } else {
                "Stop recording to check the input."
            })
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

impl ProcessingSettings {
    /// A pasted key never stays for another service.
    fn set_draft(&mut self, draft: Config) {
        if draft == self.draft {
            return;
        }
        if self.draft.input != draft.input {
            self.sound = None;
        }
        for slot in SLOTS {
            if self.draft.service(slot) != draft.service(slot) {
                self.keys_mut(slot).clear();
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
        self.draft.setting(setting)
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

    pub fn discard_settings(&mut self) {
        let draft = self.draft.clone();
        self.set_draft(self.saved.clone());
        self.left.clear();
        SLOTS
            .into_iter()
            .for_each(|slot| self.keys_mut(slot).clear());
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
        self.draft.provider == CodexCli
    }

    pub fn codex_found(&self) -> bool {
        self.codex_found
    }

    /// A change that would drop a pasted key asks first.
    pub fn edit_service(&mut self, change: ServiceEdit) {
        if self.question.is_some() {
            return;
        }
        let slot = match &change {
            ServiceEdit::Service(choice) if *choice == self.selected_service(choice.slot) => None,
            ServiceEdit::Service(choice) => Some(choice.slot),
            ServiceEdit::Text(Setting::SpeechUrl, _) => Some(KeySlot::Speech),
            ServiceEdit::Text(Setting::LlmUrl, _) => Some(KeySlot::Llm),
            ServiceEdit::Text(..) => None,
        };
        if let Some(slot) = slot.filter(|slot| self.pasted_key(*slot)) {
            self.question = Some(Question::ChangeService(slot, change));
        } else {
            self.apply_service(change);
        }
    }

    pub fn agree(&mut self) {
        match self.question.take() {
            Some(Question::ChangeService(_, change)) => self.apply_service(change),
            Some(Question::Remove(key)) => self.remove_key(&key),
            Some(Question::Replace { repair, .. }) => self.commit(repair),
            Some(Question::Discard) => self.discard_settings(),
            None => {}
        }
    }

    pub fn apply_service(&mut self, change: ServiceEdit) {
        let saved = self.saved.clone();
        match change {
            ServiceEdit::Text(setting, words) => self.edit(|draft| match setting {
                Setting::SpeechUrl => draft.speech_url = words,
                Setting::SpeechModel => draft.speech_model = words,
                Setting::LlmUrl => draft.llm_url = words,
                Setting::LlmModel => draft.llm_model = words,
            }),
            ServiceEdit::Service(chosen) => {
                let slot = chosen.slot;
                let now = self.selected_service(slot);
                self.left.insert(now, self.draft.clone());
                let back = chosen == ServiceChoice::of(slot, saved.service(slot));
                let back = self.left.remove(&chosen).or(back.then_some(saved));
                let back = back.as_ref().map(|config| config.chosen(slot));
                let service = back.unwrap_or(chosen.service());
                self.edit(|draft| draft.choose(slot, service));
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
        let shown = SLOTS.map(|slot| self.shown_key(slot).filter(|_| self.just_saved));
        let shown = || shown.iter().flatten();
        let fault = |key: &&Key| self.keys[key.service.slot as usize].fault(key);
        let waits = self.key_wait().or(match self.file {
            FileState::Unreadable(_) => Some("Read the settings file again, or replace it, first."),
            FileState::Gone => Some("Make the settings file again first."),
            _ => None,
        });
        Save {
            changed: self.settings_unsaved(),
            waits: waits.map(Into::into),
            conflict: self.file == FileState::Conflict,
            failed: self.save_error.is_some() || shown().any(|key| fault(key).is_some()),
            saved: self.just_saved && !shown().any(|key| key.held.is_some()),
            ..Save::default()
        }
    }

    pub fn save_settings(&mut self) {
        if self.save_state().can_save() {
            self.save_form(false);
        }
    }

    /// The saved keys that a save now replaces, or nothing while a question or a key holds the save.
    fn replaced_keys(&self) -> Option<Vec<KeyRow>> {
        if self.question.is_some() || self.key_wait().is_some() {
            return None;
        }
        let pasted = SLOTS.into_iter().filter(|slot| self.pasted_key(*slot));
        let replaced = pasted.filter_map(|slot| self.shown_key(slot));
        Some(replaced.map(|key| self.key_row(key)).collect())
    }

    /// Asks before any write that would replace a saved key.
    fn save_form(&mut self, repair: bool) {
        let Some(keys) = self.replaced_keys() else {
            return;
        };
        if keys.is_empty() {
            self.commit(repair);
        } else {
            self.question = Some(Question::Replace { keys, repair });
        }
    }

    fn commit(&mut self, repair: bool) {
        self.save_error = None;
        if !self.write_file(repair) {
            return;
        }
        self.saved = self.draft.clone();
        self.left.clear();
        self.focus = None;
        self.just_saved = true;
        self.acts.changed(FORM);
        for slot in SLOTS {
            if self.pasted_key(slot)
                && let Some(service) = self.saved.key_service(slot)
            {
                let keys = self.keys_mut(slot);
                let secret = Zeroizing::new(keys.typing.trim().to_owned());
                keys.entry(&service).held = Some((secret, String::new()));
                keys.clear();
                self.run_errand(slot, Errand::Save(service));
            }
        }
    }

    /// An outside edit that changed nothing of the form gets one more try.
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
                Ok(()) => {
                    (self.seen, self.file) = (Some(bytes), FileState::InStep);
                    return true;
                }
                Err(reason) if reason.changed() => {
                    self.read_file();
                    if self.file != FileState::InStep {
                        return false;
                    }
                    if repair {
                        break;
                    }
                }
                Err(reason) => {
                    self.save_error = Some(reason.words(&path));
                    return false;
                }
            }
        }
        self.save_error = Some("The settings file changed again. Check it and try again.".into());
        false
    }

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
        self.left.clear();
        self.file = FileState::InStep;
        if follow {
            self.set_draft(self.saved.clone());
        } else if !same {
            self.file = FileState::Conflict;
        }
    }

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
        // Save can come later, so the version in the file is kept at the choice.
        if matches!(press, Press::Replace | Press::KeepMine)
            && let Some(path) = &self.path
            && let Err(why) = history::keep_first(path)
        {
            self.save_error = Some(why);
            return;
        }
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

    pub fn comparison(&self) -> Option<[String; 2]> {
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
        Some(sides)
    }

    pub fn notes(&self, visible_warnings: &[Setting]) -> Vec<Note> {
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
        let changed = |slot| self.draft.service(slot) != self.saved.service(slot);
        if SLOTS.into_iter().any(changed) {
            note(
                Tone::Info,
                "Select Save settings to switch services.".into(),
            );
        } else if let Some(SettingsLink { words, repair }) = self.problem(AudioPlan::All)
            && !matches!(repair, Repair::Key(_))
            && !matches!(repair, Repair::Field(field) if visible_warnings.contains(&field))
        {
            // The field of a missing key says so itself.
            let words = words.trim_end_matches('.').replace(" in Settings", "");
            note(Tone::Info, format!("{words}."));
        }
        notes
    }
}

impl ProcessingSettings {
    /// Each change of a key, its service or its address goes through here, and ends the question
    /// that the DM read before it.
    fn keys_mut(&mut self, slot: KeySlot) -> &mut Keys {
        self.question.take_if(|question| match question {
            Question::Discard => false,
            Question::Replace { .. } => true,
            Question::ChangeService(at, _) => *at == slot,
            Question::Remove(key) => key.service.slot == slot,
        });
        &mut self.keys[slot as usize]
    }

    fn run_errand(&mut self, slot: KeySlot, errand: Errand) {
        let (ctx, vault) = (self.ctx.clone(), self.vault.clone());
        self.keys_mut(slot).run(&ctx, &vault, slot, errand);
    }

    pub fn check_keys(&mut self, slot: KeySlot) {
        self.run_errand(slot, Errand::List);
    }

    fn usable_key(&self, slot: KeySlot) -> Option<&Key> {
        let key = self.keys[slot as usize].key(&self.saved.key_service(slot)?);
        key.filter(|key| key.usable())
    }

    pub fn has_key(&self, slot: KeySlot) -> bool {
        self.usable_key(slot).is_some()
    }

    fn shown_key(&self, slot: KeySlot) -> Option<&Key> {
        self.keys[slot as usize].key(&self.draft.key_service(slot)?)
    }

    fn key_wait(&self) -> Option<&'static str> {
        let mut pasted = SLOTS.into_iter().filter(|slot| self.pasted_key(*slot));
        pasted.find_map(|slot| {
            let keys = &self.keys[slot as usize];
            match (&keys.errand, &keys.list_fault) {
                _ if self.draft.key_service(slot).is_none() => {
                    Some("Enter a valid service address before saving a key.")
                }
                (Some(_), _) => Some(WAIT),
                (_, Some(_)) => Some("Check the saved keys again before saving a new key."),
                _ => None,
            }
        })
    }

    fn key_row(&self, key: &Key) -> KeyRow {
        let KeyService { slot, address, .. } = &key.service;
        let provider = key.service.provider;
        let api = match provider {
            Anthropic => "Anthropic",
            _ => "OpenAI-compatible service",
        };
        let name = key_name(*slot, provider, address);
        let keys = &self.keys[*slot as usize];
        let doing = keys.doing(Some(&key.service));
        KeyRow {
            service: key.service.clone(),
            name: capital(&name),
            remove: format!("Remove {name}"),
            detail: format!("{api} · {}", shown_address(address)),
            temporary: key.held.is_some() && doing.is_none(),
            pending: doing.or(keys.errand.is_some().then_some(WAIT)),
            error: keys.fault(key),
        }
    }

    pub fn other_keys(&self) -> Vec<KeyRow> {
        let shown = SLOTS.map(|slot| self.draft.key_service(slot));
        let known = self.keys.iter().flat_map(|keys| &keys.known);
        let other = known.filter(|key| !shown.iter().flatten().any(|s| *s == key.service));
        other.map(|key| self.key_row(key)).collect()
    }

    pub fn listing(&self, slot: KeySlot) -> Option<Result<&'static str, &str>> {
        let keys = &self.keys[slot as usize];
        match (&keys.errand, &keys.list_fault) {
            (Some((Errand::List, _)), _) => keys.doing(None).map(Ok),
            (_, error) => error.as_deref().map(Err),
        }
    }

    pub fn key_view(&self, slot: KeySlot) -> KeyView {
        let keys = &self.keys[slot as usize];
        let key = self.shown_key(slot);
        let row = key.map(|key| self.key_row(key));
        let (provider, address) = self.draft.service(slot);
        let other = match keys.known.as_slice() {
            [only] => Some(&only.service),
            _ => None,
        };
        let other = other.filter(|_| key.is_none() && !keys.pasted() && !super::is_local(address));
        let failed = self.listing(slot).and_then(Result::err);
        let held = row.as_ref().is_some_and(|row| row.temporary);
        KeyView {
            typing: keys.typing.to_string(),
            revision: keys.revision,
            saved: key.is_some_and(|key| key.held.is_none() && key.saved == Saved::Yes),
            fits: key.is_some_and(Key::usable),
            needed: key.is_none() && !keys.pasted() && !super::is_local(address),
            retry: failed.is_some() || held && !keys.pasted(),
            pending: keys.doing(key.map(|key| &key.service)),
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
        let keys = &self.keys[slot as usize];
        if keys.revision != revision || *keys.typing == words {
            return false;
        }
        self.keys_mut(slot).typing = Zeroizing::new(words.to_owned());
        self.just_saved = false;
        self.acts.changed(FORM);
        true
    }

    pub fn retry_key(&mut self, slot: KeySlot) {
        if matches!(self.listing(slot), Some(Err(_))) {
            self.check_keys(slot);
        } else if let Some(key) = self.shown_key(slot) {
            self.save_again(&self.key_row(key));
        }
    }

    pub fn save_again(&mut self, row: &KeyRow) {
        let slot = row.service.slot;
        let keys = &self.keys[slot as usize];
        let held = keys.key(&row.service).and_then(Key::secret);
        if keys.errand.is_none() && held.is_some() {
            self.run_errand(slot, Errand::Save(row.service.clone()));
        }
    }

    pub fn remove_key(&mut self, row: &KeyRow) {
        let (slot, service) = (row.service.slot, &row.service);
        if self.keys[slot as usize].errand.is_some() {
            return;
        }
        let key = self.keys_mut(slot).entry(service);
        if key.held.take().is_none() {
            key.saved = Saved::Unwanted(String::new());
            self.run_errand(slot, Errand::Remove(service.clone()));
        } else {
            self.keys_mut(slot).drop_unknown();
        }
    }

    pub fn changing_keys(&self) -> bool {
        let changing = |keys: &Keys| !matches!(keys.errand, None | Some((Errand::List, _)));
        self.keys.iter().any(changing)
    }

    /// A pasted key that takes the place of a saved one needs an answer first.
    pub fn can_save_on_close(&self) -> bool {
        self.save_state().can_save() && self.replaced_keys().is_some_and(|keys| keys.is_empty())
    }

    /// The keys go to the password manager after this.
    pub fn save_for_close(&mut self) -> bool {
        if self.can_save_on_close() {
            self.save_form(false);
        }
        !self.settings_unsaved()
    }

    pub fn key_close_warning(&self) -> Option<String> {
        if self.changing_keys() {
            return Some("Closing now may interrupt saving or removing an API key.".into());
        }
        let names = self.unsaved_keys();
        (!names.is_empty()).then(|| format!("{} will be lost on close.", names.join(", ")))
    }

    /// The keys that no password manager has.
    pub fn unsaved_keys(&self) -> Vec<String> {
        let mut names = Vec::new();
        for slot in SLOTS {
            let keys = &self.keys[slot as usize];
            let typed = keys.pasted().then(|| self.draft.service(slot));
            let held = keys.known.iter().filter(|key| key.held.is_some());
            let held = held.map(|key| (key.service.provider, key.service.address.as_str()));
            names.extend(
                typed
                    .into_iter()
                    .chain(held)
                    .map(|(p, a)| capital(&key_name(slot, p, a))),
            );
        }
        names.dedup();
        names
    }

    pub fn problem(&self, plan: AudioPlan) -> Option<SettingsLink> {
        if let Some((field, words)) = self.saved.field_problem(plan) {
            return Some(SettingsLink {
                words,
                repair: Repair::Field(field),
            });
        }
        let codex = self.saved.provider == CodexCli;
        let needs = |slot| !self.has_key(slot) && !super::is_local(self.saved.service(slot).1);
        let slot = if plan.sends_audio() && needs(KeySlot::Speech) {
            KeySlot::Speech
        } else if codex && !self.codex_found {
            let words = "The codex command was not found. Install Codex, or choose another transcript and summary service in Settings.".into();
            return Some(SettingsLink {
                words,
                repair: Repair::Service(KeySlot::Llm),
            });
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
        let repair = self
            .saved
            .key_service(slot)
            .map_or(Repair::Service(slot), Repair::Key);
        Some(SettingsLink { words, repair })
    }

    pub fn start(
        &self,
        ctx: &StateContext,
        input: SessionInput,
        plan: super::ProcessingPlan,
    ) -> super::Job {
        let request = Request {
            campaign: input.campaign,
            recording: input.recording,
            config: self.in_use().clone(),
            context: input.context,
            speech_hint: input.speech_hint,
            speech_key: None,
            llm_key: None,
            codex_program: "codex".into(),
            replace: input.replace,
        };
        super::start(ctx, request, plan, self.key_loader(plan.audio))
    }

    /// Takes the keys of the saved services now, and reads them on the worker.
    fn key_loader(
        &self,
        plan: AudioPlan,
    ) -> impl FnOnce(&mut Request) -> Result<(), String> + Send + 'static + use<> {
        let vault = self.vault.clone();
        let source = |slot| {
            let key = self.usable_key(slot)?;
            Some((key.service.clone(), key.secret()))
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

    /// Wait for the right service before focusing a key, model or address in its draft.
    pub fn take_service_focus(
        &mut self,
        slot: KeySlot,
        fields: [Setting; 2],
    ) -> Option<ServiceFocus> {
        use ServiceFocus::*;
        let Some(RecordingDestination::Processing(link)) = &self.focus else {
            return None;
        };
        let focus = match &link.repair {
            Repair::Key(key) if key.slot == slot => {
                if self.draft.key_service(slot).as_ref() != Some(key) {
                    let name = service_name(slot, key.provider, &key.address);
                    return Some(Mismatch(format!(
                        "The recording needs a key for {name}. Your draft uses a different service. Check the service before pasting a key."
                    )));
                }
                Key
            }
            Repair::Field(field) if fields.contains(field) => {
                let saved = ServiceChoice::of(slot, self.saved.service(slot));
                if self.selected_service(slot) != saved {
                    return Some(Mismatch(format!(
                        "Your draft uses a different service. Save your changes to use it, or return to “{}”.",
                        saved.name()
                    )));
                }
                Field(*field)
            }
            Repair::Service(at) if *at == slot => Choice,
            _ => return None,
        };
        self.focus = None;
        Some(focus)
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

    pub fn simulate_input(&mut self, name: &str) {
        self.saved.input = Some(name.to_owned());
        self.draft.input = Some(name.to_owned());
    }

    pub fn simulate_prompt_conflict(&mut self, mine: &str, theirs: &str) {
        self.set_prompt(Prompt::Clean, mine);
        self.saved.clean_prompt = theirs.to_owned();
        self.file = FileState::Conflict;
    }

    pub fn lock_keyring(&mut self, slot: Option<KeySlot>) {
        let service = slot.and_then(|slot| self.draft.key_service(slot));
        self.vault.lock(service.as_ref());
    }

    /// Counts the keys of a service in the test's keyring, also after the app has closed.
    pub fn key_count(&self, slot: KeySlot) -> impl Fn() -> usize + use<> {
        let keyring = self.vault.clone();
        move || keyring.list(slot).map_or(0, |keys| keys.len())
    }

    pub fn simulate_failed_key_save(&mut self, slot: KeySlot) {
        let service = self.draft.key_service(slot).expect("service with a key");
        let keys = &mut self.keys[slot as usize];
        let secret = Zeroizing::new("failed-key-fixture".into());
        keys.entry(&service).held = Some((secret, "Locked.".into()));
    }

    pub fn simulate_keys(&mut self) {
        for slot in SLOTS {
            if let Some(service) = self.saved.key_service(slot) {
                self.vault.save(&service, "fixture").expect("fixture key");
                let keys = &mut self.keys[slot as usize];
                keys.errand = None;
                keys.entry(&service).saved = Saved::Yes;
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
    use super::Setting::SpeechModel;
    use super::*;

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

    fn fixture() -> (tempfile::TempDir, PathBuf, ProcessingSettings) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(FILE);
        let form = opened(&path);
        (folder, path, form)
    }

    impl ProcessingSettings {
        fn on_disk(&self) -> Value {
            let bytes = fs::read(self.path.as_ref().unwrap()).unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }

        /// Another program changes one field of the file.
        fn outside(&self, field: &str, value: impl Into<Value>) {
            let mut file = self.on_disk();
            file[field] = value.into();
            fs::write(self.path.as_ref().unwrap(), file.to_string()).unwrap();
        }

        fn set(&mut self, words: &str) {
            self.apply_service(ServiceEdit::Text(SpeechModel, words.into()));
        }

        fn paste(&mut self, slot: KeySlot, words: &str) {
            let revision = self.key_view(slot).revision;
            self.edit_key(slot, revision, words);
        }

        fn finish_keys(&mut self) {
            while self.keys.iter().any(|keys| keys.errand.is_some()) {
                self.keys.iter_mut().for_each(Keys::poll);
                std::thread::yield_now();
            }
        }

        /// What a job would send to the service in use.
        fn sent(&self, slot: KeySlot) -> Option<String> {
            let (context, codex_program) = Default::default();
            let mut request = Request {
                campaign: None,
                recording: PathBuf::new(),
                config: self.in_use().clone(),
                context,
                speech_hint: String::new(),
                speech_key: None,
                llm_key: None,
                codex_program,
                replace: None,
            };
            self.key_loader(AudioPlan::All)(&mut request).unwrap();
            let keys = [request.speech_key, request.llm_key];
            keys[slot as usize].as_ref().map(|key| key.to_string())
        }
    }

    #[test]
    fn edits_wait_for_save_and_a_save_keeps_an_outside_edit() {
        let (folder, path, mut form) = fixture();
        let mut drafts = recovery::Drafts::new(None);
        form.set_prompt(Prompt::Clean, "My words.");
        form.paste(Speech, "private-key");
        form.recover(&mut drafts);
        assert!(!serde_json::to_string(&drafts).unwrap().contains("private"));
        drafts.restart();
        form = opened(&path);
        form.recover(&mut drafts);
        assert_eq!(form.prompt(Prompt::Clean), "My words.");
        assert!(!path.exists(), "an edit writes nothing");
        form.save_settings();
        form.recover(&mut drafts);
        assert!(drafts.is_empty());
        assert_eq!(form.on_disk()["clean_prompt"], "My words.");

        form.set("mine");
        // A field that Splat does not know stays. A change on both sides waits, also after a crash.
        form.outside("later_setting", 7);
        form.save_settings();
        assert_eq!(form.on_disk()["speech_model"], "mine");
        assert_eq!(form.on_disk()["later_setting"], 7);
        form.set("mine again");
        form.recover(&mut drafts);
        form.outside("speech_model", "theirs");
        for _ in 0..2 {
            drafts.restart();
            form = opened(&path);
            form.recover(&mut drafts);
            form.save_settings();
            assert_eq!(form.on_disk()["speech_model"], "theirs");
            assert_eq!(form.comparison().unwrap(), ["mine again", "theirs"]);
            assert_eq!(form.setting(SpeechModel), "mine again");
        }
        // A choice that the history cannot follow stays open.
        let config = tempfile::tempdir().unwrap();
        let history = history::broken(config.path(), folder.path());
        form.file_choice(Press::KeepMine);
        assert!(form.save_error.as_ref().unwrap().contains("history.sqlite"));
        form.save_settings();
        assert_eq!(form.on_disk()["speech_model"], "theirs");
        drop(history);
        form.file_choice(Press::KeepMine);
        form.save_settings();
        assert_eq!(form.on_disk()["speech_model"], "mine again");
    }

    #[test]
    fn a_broken_or_missing_file_waits_for_the_dm() {
        let (folder, path, mut form) = fixture();
        form.save_form(false);
        form.simulate_keys();
        form.set("mine");
        fs::write(&path, "{ not settings").unwrap();
        for _ in 0..2 {
            form.save_settings();
            form.file_choice(Press::ReadAgain);
        }
        assert_eq!(fs::read(&path).unwrap(), b"{ not settings");
        form.paste(Speech, "replacement");
        form.file_choice(Press::Replace);
        assert!(form.question.is_some(), "ask before a key goes");
        // The DM repairs the file while Splat asks.
        fs::write(&path, r#"{"repaired": true}"#).unwrap();
        form.agree();
        assert_eq!(fs::read(&path).unwrap(), br#"{"repaired": true}"#);
        assert_eq!(form.key_view(Speech).typing, "replacement");
        form.paste(Speech, "");
        let config = tempfile::tempdir().unwrap();
        let history = history::broken(config.path(), folder.path());
        form.file_choice(Press::Replace);
        assert_eq!(fs::read(&path).unwrap(), br#"{"repaired": true}"#);
        drop(history);
        form.file_choice(Press::Replace);
        assert_eq!(form.on_disk()["speech_model"], "mine");

        fs::remove_file(&path).unwrap();
        form.set("after delete");
        for _ in 0..2 {
            form.save_settings();
        }
        assert!(!path.exists());
        form.file_choice(Press::MakeAgain);
        assert_eq!(form.on_disk()["speech_model"], "after delete");

        // A write that fails keeps the form and the pasted key.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        form.set("not saved");
        form.paste(Speech, "pasted");
        form.save_settings();
        assert_eq!(form.setting(SpeechModel), "not saved");
        assert_eq!(form.in_use().speech_model, "after delete");
        assert_eq!(form.key_view(Speech).typing, "pasted");
        assert_eq!(form.sent(Speech).as_deref(), Some("fixture"));
    }

    #[test]
    fn a_key_goes_only_to_the_service_it_was_saved_for() {
        for (slot, other) in [(Speech, "Groq"), (Llm, "Anthropic")] {
            let (_folder, path, mut form) = fixture();
            form.choose_service(slot, "OpenAI");
            form.paste(slot, "first");
            form.save_settings();
            form.finish_keys();
            assert_eq!(form.sent(slot).as_deref(), Some("first"));
            form.paste(slot, "pasted");
            let old = form.key_view(slot).revision;
            form.choose_service(slot, other);
            assert!(!form.edit_key(slot, old, "late"), "the old field is gone");
            assert!(form.key_view(slot).typing.is_empty());
            form.save_settings();
            assert_eq!(form.sent(slot), None);

            // A locked keyring: the key works until Splat closes, and shows in no words.
            let service = form.draft.key_service(slot);
            form.vault.lock(service.as_ref());
            form.paste(slot, "private-2");
            form.save_settings();
            form.finish_keys();
            assert_eq!(form.sent(slot).as_deref(), Some("private-2"));
            let lost = form.key_close_warning().unwrap();
            assert!(lost.contains(other) && !lost.contains("private-2"));
            assert!(!fs::read_to_string(&path).unwrap().contains("private-2"));
            // The question was about the temporary key. The answer comes when it is saved.
            form.question = form.key_view(slot).remove.map(Question::Remove);
            form.vault.lock(None);
            form.retry_key(slot);
            form.finish_keys();
            form.agree();
            form.finish_keys();
            assert!(form.key_view(slot).saved && form.key_close_warning().is_none());

            // A held key goes and the saved one shows again. One that could not go is not sent.
            form.vault.lock(service.as_ref());
            form.paste(slot, "another");
            form.save_settings();
            assert!(form.question.is_some());
            form.paste(slot, "third");
            form.agree();
            assert_eq!(
                form.key_view(slot).typing,
                "third",
                "not the key in the question"
            );
            form.save_settings();
            form.agree();
            form.finish_keys();
            form.finish_keys();
            for sent in [Some("third"), Some("private-2"), None] {
                assert_eq!(form.sent(slot).as_deref(), sent);
                if let Some(key) = form.key_view(slot).remove {
                    form.remove_key(&key);
                    form.finish_keys();
                }
            }
            // Also after another service got a key.
            form.choose_service(slot, "OpenAI");
            form.paste(slot, "next");
            form.save_settings();
            form.agree();
            form.finish_keys();
            assert_eq!(form.sent(slot).as_deref(), Some("next"));
            form.choose_service(slot, other);
            form.save_settings();
            assert!(form.sent(slot).is_none() && form.key_view(slot).fault.is_some());

            // An outside edit of the service: the pasted key goes only with its own.
            form.paste(slot, "fourth");
            let field = ["speech_url", "llm_url"][slot as usize];
            form.outside(field, "https://other.example");
            form.save_settings();
            form.agree();
            assert_eq!(form.key_view(slot).typing, "fourth");
            assert!(form.comparison().is_some() && form.sent(slot).is_none());
            form.file_choice(Press::UseFile);
            assert!(form.key_view(slot).typing.is_empty());
            // The way back to the saved service, with Anthropic at an address of the DM's own.
            form.choose_service(slot, "OpenAI");
            form.choose_service(slot, "Another service");
            assert_eq!(form.draft, form.saved);
            // The model that the DM typed for a service waits there until a discard.
            let model = [SpeechModel, Setting::LlmModel][slot as usize];
            for (service, words) in [("OpenAI", "ours"), ("Another service", "theirs")] {
                form.choose_service(slot, service);
                form.apply_service(ServiceEdit::Text(model, words.into()));
            }
            form.choose_service(slot, "OpenAI");
            assert_eq!(form.setting(model), "ours");
            form.discard_settings();
            form.choose_service(slot, "OpenAI");
            assert_ne!(form.setting(model), "ours");
        }
    }

    #[test]
    fn a_recording_never_moves_to_another_input() {
        let (_folder, _, mut form) = fixture();
        form.set_input(Some("table.mic".into()));
        form.save_settings();
        // The system can list microphones that the installed recorder cannot select.
        let mut probe = recording::probe().recv().unwrap();
        probe.tool = Some(recording::Tool::Arecord);
        form.probe = Some(probe);
        assert!(form.ready_recorder().is_err() && form.sound_lock().is_some());
        form.set_input(None);
        assert!(form.ready_recorder().is_err() && form.sound_lock().is_none());
        form.save_settings();
        assert_eq!(form.ready_recorder(), Ok(recording::Tool::Arecord));
        form.recording_now = true;
        assert_eq!(
            form.sound_lock(),
            Some("Stop recording to check the input.")
        );
    }
}
