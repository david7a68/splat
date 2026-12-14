//! The recording settings' reads and acts, free of any toolkit, for the GPUI tab
//! (`src/gui/pages/settings/recording.rs`).
pub use super::super::Setting;
use super::{
    Config, Directory, FormWrite, KeyService, KeySlot, KeyState, KeyTarget, LLM_CHOICES,
    OPENAI_COMPATIBLE, OTHER_SERVICE, Preset, ProcessingKey, ProcessingSettings, Provider,
    SPEECH_CHOICES, ServiceChoice, SettingsFault, key_service_name, key_task,
};
use crate::credentials;
use crate::design::outcome::{Fault as _, plain::PlainLine};
use crate::recording::Probe;
use zeroize::Zeroize as _;

/// Which of the two prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Clean,
    Review,
}

impl Prompt {
    /// Its field in the settings file.
    pub(super) fn field(self) -> &'static str {
        match self {
            Self::Clean => "clean_prompt",
            Self::Review => "review_prompt",
        }
    }
}

/// A press in the Recording tab's footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// `Undo change to … instructions`, of a Reset.
    UndoReset(Prompt),
    /// `Undo discard of …`, of the form's Discard.
    UndoDiscard,
    /// The settings file could not be read: read it again.
    ReadAgain,
    /// The settings file could not be read: replace it with the form's settings.
    Replace,
    /// The settings file is gone: make it again with the form's settings.
    MakeAgain,
    /// Read both versions before choosing.
    Compare,
    /// Fields changed in the form and in the file: the file's words go into the form.
    UseFile,
    /// Fields changed in the form and in the file: the form's words stay, and Save writes them.
    KeepMine,
}

/// The Recording and processing form: the owner of its Discard's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingForm;

crate::design::results::result_scope!(RecordingForm, ());

/// `Discard` of the form: the draft it dropped.
pub struct FormDiscard {
    draft: Config,
}

impl crate::design::results::Kept for FormDiscard {
    type Owner = RecordingForm;
    // The form's next edit, Save or Discard, and any read of the file (`read_file`).
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> RecordingForm {
        RecordingForm
    }
}

impl FormDiscard {
    /// `Recording and processing changes discarded.` with `Undo discard of recording and
    /// processing changes`.
    pub(super) fn outcome() -> crate::design::outcome::KeptOutcome<Press> {
        use crate::design::outcome::{KeptOutcome, Notice, UndoStep, Verb};
        KeptOutcome::Notice(
            Notice::new(crate::sentence!(
                "Discarded the recording and processing changes."
            )),
            UndoStep::of(Verb::Discard, "recording and processing changes")
                .pressed_as(Press::UndoDiscard),
        )
    }
}

crate::design::results::result_scope!(Prompt, ());

/// A `Reset` of an instruction: the DM's words it replaced.
pub struct PromptReset {
    prompt: Prompt,
    words: String,
}

impl crate::design::results::Kept for PromptReset {
    type Owner = Prompt;
    // The DM's edit of the same instruction (`set_prompt`).
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Prompt {
        self.prompt
    }
}

impl PromptReset {
    /// `First pass instructions are Splat’s own again.` with `Undo change to first pass
    /// instructions`.
    pub(super) fn outcome(&self) -> crate::design::outcome::KeptOutcome<Press> {
        use crate::design::outcome::{KeptOutcome, Notice, UndoStep, Verb};
        let (said, object) = match self.prompt {
            Prompt::Clean => (
                crate::sentence!("First pass instructions are Splat’s own again."),
                "first pass instructions",
            ),
            Prompt::Review => (
                crate::sentence!("Second pass instructions are Splat’s own again."),
                "second pass instructions",
            ),
        };
        KeptOutcome::Notice(
            Notice::new(said),
            UndoStep::of(Verb::Change, object).pressed_as(Press::UndoReset(self.prompt)),
        )
    }
}

/// What the recorder search found, as the Recording group says it.
pub enum Recorder {
    /// Still looking.
    Looking,
    /// No recorder is installed.
    None(String),
    /// Found: its words, and the inputs when it can choose one.
    Found {
        help: String,
        inputs: Option<Vec<(Option<String>, String)>>,
    },
}

/// Confirmation belongs to this particular key, even after a replacement for the same service.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyRemoval {
    slot: KeySlot,
    owner: Option<KeyService>,
    revision: u64,
    pub label: String,
    pub description: String,
    pub detail: String,
    pub temporary: bool,
    pub pending: Option<&'static str>,
    pub error: Option<String>,
}

/// All replacements confirmed together before Save writes any part of the form.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyReplacement {
    pub keys: Vec<KeyRemoval>,
    action: FormWrite,
    edits: [u64; 2],
}

/// The service list can be incomplete even when the selected service needs no key.
pub enum ServiceCheck<'a> {
    Ready,
    Busy(&'static str),
    Unavailable(&'a str),
}

/// One API key's row, as a page shows it.
pub struct KeyView {
    pub typing: String,
    pub saved: bool,
    pub held: bool,
    pub fits: bool,
    /// `Remove speech key (OpenAI)`.
    pub remove: Option<KeyRemoval>,
    pub retry: Option<&'static str>,
    pub revision: u64,
    pub pending: Option<&'static str>,
    /// The key saved for another service, in words.
    pub for_another: Option<String>,
    /// The keyring's words when it did not keep or remove the key.
    pub not_kept: Option<String>,
}

impl KeyState {
    fn progress(&self) -> Option<&'static str> {
        match self {
            Self::Saving(..) => Some("Saving the key…"),
            Self::Removing(..) => Some("Removing the key…"),
            _ => None,
        }
    }

    fn fault(&self) -> Option<String> {
        match self {
            Self::Held(_, _, error) => {
                Some(SettingsFault::KeyNotKept(error).cause().as_str().to_owned())
            }
            Self::RemoveFailed(_, error) => Some(format!(
                "{error} The key may still be saved. Try removing it again."
            )),
            _ => None,
        }
    }
}

fn presets(slot: KeySlot) -> &'static [Preset] {
    match slot {
        KeySlot::Speech => &SPEECH_CHOICES,
        KeySlot::Llm => &LLM_CHOICES,
    }
}

impl ProcessingSettings {
    /// The recorder, and the inputs it can choose from (a chosen input not plugged in now stays,
    /// and says so).
    pub fn recorder(&self) -> Recorder {
        match &self.probe {
            None => Recorder::Looking,
            Some(Probe { tool: None, .. }) => {
                Recorder::None(SettingsFault::NoRecorder.cause().as_str().to_owned())
            }
            Some(Probe {
                tool: Some(tool),
                inputs,
            }) => Recorder::Found {
                help: format!(
                    "Records with {} as 16 kHz mono WAV. Audio goes to Recordings in the session folder.",
                    tool.name()
                ),
                inputs: tool.can_choose_input().then(|| {
                    let mut choices = vec![(None, "System default".to_owned())];
                    choices.extend(
                        inputs
                            .iter()
                            .map(|input| (Some(input.name.clone()), input.description.clone())),
                    );
                    if let Some(name) = self
                        .draft
                        .input
                        .clone()
                        .filter(|name| !inputs.iter().any(|input| input.name == *name))
                    {
                        let words = format!("{name} (not found now)");
                        choices.push((Some(name), words));
                    }
                    choices
                }),
            },
        }
    }

    /// The input the form shows as chosen (`None`: the system default).
    pub fn chosen_input(&self) -> Option<&str> {
        self.draft.input.as_deref()
    }

    /// The one edit of the form: `change` applies to the draft only. When it changed the draft,
    /// the row stops saying `Saved` and Discard's Undo ends. True when it changed.
    fn edit(&mut self, change: impl FnOnce(&mut Config)) -> bool {
        let mut draft = self.draft.clone();
        change(&mut draft);
        if draft == self.draft {
            return false;
        }
        self.replace_draft(draft);
        self.just_saved = false;
        self.discards.owner_changed(&RecordingForm);
        true
    }

    /// The DM chose an input (`None`: the system default).
    pub fn set_input(&mut self, input: Option<String>) {
        self.edit(|draft| draft.input = input);
    }

    fn selected_service(&self, slot: KeySlot) -> &'static str {
        let (provider, address) = self.draft.service(slot);
        presets(slot)
            .iter()
            .find(|(_, kind, url, _)| provider == *kind && address == *url)
            .map_or(OTHER_SERVICE, |(name, ..)| name)
    }

    /// The service names a choice lists, and the one chosen now.
    pub fn services(&self, slot: KeySlot) -> (Vec<&'static str>, &'static str) {
        let names = presets(slot)
            .iter()
            .map(|(name, ..)| *name)
            .chain([OTHER_SERVICE])
            .collect();
        (names, self.selected_service(slot))
    }

    /// The DM chose a service: its address and model fill in.
    pub fn choose_service(&mut self, slot: KeySlot, chosen: &str) {
        let current = self.selected_service(slot);
        if chosen == current {
            return;
        }
        let (provider, address) = self.draft.service(slot);
        let model = match slot {
            KeySlot::Speech => &self.draft.speech_model,
            KeySlot::Llm => &self.draft.llm_model,
        };
        self.choices
            .retain(|choice| choice.slot != slot || choice.preset != current);
        self.choices.push(ServiceChoice {
            slot,
            preset: current,
            provider,
            url: address.to_owned(),
            model: model.clone(),
        });
        let (provider, url, model) = if let Some(at) = self
            .choices
            .iter()
            .position(|choice| choice.slot == slot && choice.preset == chosen)
        {
            let choice = self.choices.swap_remove(at);
            (choice.provider, choice.url, choice.model)
        } else {
            let (_, provider, url, model) = presets(slot)
                .iter()
                .find(|(name, ..)| *name == chosen)
                .copied()
                .unwrap_or((OTHER_SERVICE, OPENAI_COMPATIBLE, "", ""));
            (provider, url.to_owned(), model.to_owned())
        };
        self.edit(|draft| match slot {
            KeySlot::Speech => {
                draft.speech_url = url;
                draft.speech_model = model;
            }
            KeySlot::Llm => {
                draft.provider = provider;
                draft.llm_url = url;
                draft.llm_model = model;
            }
        });
    }

    /// The transcript service the form shows is the Codex command (no address, no key).
    pub fn uses_codex(&self) -> bool {
        self.draft.provider == Provider::CodexCli
    }

    /// The Codex command is on this computer.
    pub fn codex_found(&self) -> bool {
        self.codex_found
    }

    pub fn setting(&self, setting: Setting) -> &str {
        setting.read(&self.draft)
    }

    pub fn setting_is_blank(&self, setting: Setting) -> bool {
        setting.is_blank(&self.draft)
    }

    /// An edit of a text setting changes the draft.
    pub fn set_setting(&mut self, setting: Setting, words: &str) {
        self.edit(|draft| {
            *match setting {
                Setting::SpeechUrl => &mut draft.speech_url,
                Setting::SpeechModel => &mut draft.speech_model,
                Setting::LlmUrl => &mut draft.llm_url,
                Setting::LlmModel => &mut draft.llm_model,
            } = words.to_owned();
        });
    }

    pub fn prompt(&self, prompt: Prompt) -> &str {
        match prompt {
            Prompt::Clean => &self.draft.clean_prompt,
            Prompt::Review => &self.draft.review_prompt,
        }
    }

    /// The prompt differs from Splat's own (`Reset` shows).
    pub fn prompt_changed(&self, prompt: Prompt) -> bool {
        self.prompt(prompt) != Self::default_prompt(prompt)
    }

    fn default_prompt(prompt: Prompt) -> String {
        match prompt {
            Prompt::Clean => super::super::default_clean_prompt(),
            Prompt::Review => super::super::default_review_prompt(),
        }
    }

    /// The DM's edit of an instruction: it changes the draft, and ends that instruction's
    /// Reset result (its Undo would write over the edit).
    pub fn set_prompt(&mut self, prompt: Prompt, words: &str) {
        if self.write_prompt(prompt, words) {
            self.prompt_resets.owner_changed(&prompt);
        }
    }

    /// An edit of an instruction in the draft: true when its words changed.
    fn write_prompt(&mut self, prompt: Prompt, words: &str) -> bool {
        self.edit(|draft| {
            *match prompt {
                Prompt::Clean => &mut draft.clean_prompt,
                Prompt::Review => &mut draft.review_prompt,
            } = words.to_owned();
        })
    }

    /// `Reset`: Splat's own instruction comes back in the draft, and the DM's words wait in a
    /// result with Undo.
    pub fn reset_prompt(&mut self, prompt: Prompt) {
        let words = self.prompt(prompt).to_owned();
        if self.write_prompt(prompt, &Self::default_prompt(prompt)) {
            self.prompt_resets.record(PromptReset { prompt, words });
        }
    }

    /// A press in the tab's footer: an Undo puts the words it kept back in the draft; a
    /// choice about the settings file is a move of its state (`file_choice`).
    pub fn footer_press(&mut self, press: crate::design::outcome::Press<Press>) {
        match press.id {
            Press::UndoReset(_) => {
                let Some(ticket) = press.ticket else {
                    return;
                };
                let mut resets = std::mem::take(&mut self.prompt_resets);
                let _ = resets.undo_by(ticket, |reset| {
                    self.write_prompt(reset.prompt, &reset.words);
                    Ok::<(), ()>(())
                });
                self.prompt_resets = resets;
            }
            Press::UndoDiscard => {
                let Some(ticket) = press.ticket else {
                    return;
                };
                let mut discards = std::mem::take(&mut self.discards);
                let _ = discards.undo_by(ticket, |discard| {
                    self.edit(|draft| *draft = discard.draft.clone());
                    Ok::<(), ()>(())
                });
                self.discards = discards;
            }
            other => self.file_choice(other),
        }
    }

    /// The form differs from the saved settings: its save row says `Unsaved`, the rail names
    /// the draft, and closing the window asks first.
    pub fn settings_unsaved(&self) -> bool {
        self.draft != self.saved || self.pasted_keys()
    }

    /// The form's save row (`kit::SaveRow`): its state from the draft, the last Save and its
    /// failure, and the settings file's state.
    pub fn settings_state(&self) -> crate::design::DraftState<'static> {
        use crate::design::save_row::{Changed, DraftOrigin, Primary};
        let changed = self.settings_unsaved();
        let mut state = crate::design::DraftState::new(
            DraftOrigin::Saved,
            if changed { Changed::Yes } else { Changed::No },
            Primary::Draft,
        );
        let submitted = [&self.speech_key, &self.llm_key].map(|field| {
            field
                .submitted
                .as_ref()
                .and_then(|service| field.find(service))
        });
        let saving = submitted
            .iter()
            .any(|state| matches!(state, Some(KeyState::Saving(..))));
        let failed = submitted
            .iter()
            .any(|state| matches!(state, Some(KeyState::Held(..))));
        if self.just_saved && !changed && !saving && !failed {
            state = state.just_saved();
        }
        if (changed && self.save_error.is_some()) || (self.just_saved && failed) {
            state = state.not_saved();
        }
        if let Some(why) = self.key_wait().or_else(|| self.file_wait()) {
            state = state.waits(why);
        }
        state
    }

    pub fn pasted_keys(&self) -> bool {
        self.speech_key.pasted() || self.llm_key.pasted()
    }

    /// Never accept a new key without first checking whether it would replace one.
    fn key_wait(&self) -> Option<&'static str> {
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            let field = self.key(slot);
            if !field.pasted() {
                continue;
            }
            if self.draft.key_service(slot).is_none() {
                return Some("Enter a valid service address before saving a key.");
            }
            if field.writing() {
                return Some("Wait for the previous key change to finish.");
            }
            match &field.directory {
                Directory::Checking(_) => return Some("Checking for a saved key…"),
                Directory::Unavailable(_) => {
                    return Some("Check the saved keys again before saving a new key.");
                }
                _ => {}
            }
        }
        None
    }

    fn replacements(&self, action: FormWrite) -> Option<KeyReplacement> {
        let mut keys = Vec::new();
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            if self.key(slot).pasted()
                && let Some(owner) = self.draft.key_service(slot)
                && let Some(existing) = self.removal(slot, Some(&owner))
            {
                keys.push(existing);
            }
        }
        (!keys.is_empty()).then_some(KeyReplacement {
            keys,
            action,
            edits: [self.speech_key.edits, self.llm_key.edits],
        })
    }

    /// One Save for the whole form, including Ctrl+S. A confirmation precedes *any*
    /// write, so Cancel retains every edit and both old keys.
    pub fn save_settings(&mut self) {
        if self.settings_state().can_save() {
            self.save_settings_now(FormWrite::Save);
        }
    }

    pub(super) fn save_settings_now(&mut self, action: FormWrite) {
        if self.key_wait().is_some() || !action.applies(&self.file) {
            return;
        }
        self.replacing = self.replacements(action);
        if self.replacing.is_none() {
            self.commit_form(action);
        }
    }

    pub fn take_replacement(&mut self) -> Option<KeyReplacement> {
        self.replacing.take()
    }

    pub fn confirm_replacement(&mut self, confirmation: &KeyReplacement) {
        if self.key_wait().is_none()
            && self.replacements(confirmation.action).as_ref() == Some(confirmation)
        {
            self.commit_form(confirmation.action);
        }
    }

    fn commit_form(&mut self, action: FormWrite) {
        let Ok(config) = self.write_settings(action) else {
            return;
        };
        self.saved = config.clone();
        self.choices.clear();
        self.focus_key = None;
        self.draft = config;
        self.just_saved = true;
        self.discards.owner_changed(&RecordingForm);
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            self.field(slot).submitted = None;
            if self.key(slot).pasted()
                && let Some(service) = self.saved.key_service(slot)
            {
                let key = ProcessingKey::new(service.clone(), self.key(slot).typing.trim());
                let field = self.field(slot);
                field.clear();
                field.submitted = Some(service);
                self.start_saving(key);
            }
        }
    }

    fn start_saving(&mut self, key: ProcessingKey) {
        let vault = self.vault.clone();
        let slot = key.service.slot;
        let previous = self.key(slot).find(&key.service).and_then(KeyState::stamp);
        let saving = key.clone();
        let rx = key_task(&self.wake, move || vault.save(&saving, previous));
        self.field(slot)
            .put(key.service.clone(), KeyState::Saving(previous, key, rx));
    }

    /// Discard only the form edits. Neither temporary nor saved keys belong to Undo.
    pub fn discard_settings(&mut self) {
        let draft = std::mem::replace(&mut self.draft, self.saved.clone());
        self.choices.clear();
        self.speech_key.clear();
        self.llm_key.clear();
        self.just_saved = false;
        self.save_error = None;
        for prompt in [Prompt::Clean, Prompt::Review] {
            self.prompt_resets.owner_changed(&prompt);
        }
        self.discards.owner_changed(&RecordingForm);
        if draft != self.saved {
            self.discards.record(FormDiscard { draft });
        }
    }

    fn removal(&self, slot: KeySlot, owner: Option<&KeyService>) -> Option<KeyRemoval> {
        let field = self.key(slot);
        let entry = match owner {
            Some(owner) => Some((owner, field.find(owner)?)),
            None => None,
        };
        self.key_action(slot, entry, field.writing())
    }

    fn key_action(
        &self,
        slot: KeySlot,
        entry: Option<(&KeyService, &KeyState)>,
        busy: bool,
    ) -> Option<KeyRemoval> {
        let field = self.key(slot);
        let (purpose, heading) = match slot {
            KeySlot::Speech => ("speech", "Speech"),
            KeySlot::Llm => ("transcript and summary", "Transcript and summary"),
        };
        let (name, target, detail, temporary) = match entry {
            Some((owner, state)) => {
                let name = key_service_name(owner.provider, &owner.address);
                let provider = match owner.provider {
                    Provider::Anthropic => "Anthropic",
                    Provider::OpenAiCompatible => "OpenAI-compatible service",
                    Provider::CodexCli => return None,
                };
                let address = super::display_address(&owner.address);
                let (title, target, detail) = if name == address {
                    (
                        provider,
                        format!("{provider}, {address}"),
                        address.to_owned(),
                    )
                } else if name == provider {
                    (name, name.to_owned(), address.to_owned())
                } else {
                    (name, name.to_owned(), format!("{provider} · {address}"))
                };
                (title, target, detail, matches!(state, KeyState::Held(..)))
            }
            None if matches!(&field.directory, Directory::Unavailable(error) if error == credentials::UNBOUND) => {
                (
                    "unknown service",
                    "unknown service".to_owned(),
                    "Older key with no known service".to_owned(),
                    false,
                )
            }
            None => return None,
        };
        let state = entry.map(|(_, state)| state);
        let pending = state
            .and_then(KeyState::progress)
            .or(busy.then_some("Wait for the previous key change to finish."));
        let error = state.and_then(KeyState::fault);
        Some(KeyRemoval {
            pending,
            error,
            slot,
            owner: entry.map(|(owner, _)| owner.clone()),
            revision: field.edits,
            label: format!("Remove {purpose} key ({target})"),
            description: format!("{heading} key ({name})"),
            detail,
            temporary,
        })
    }

    /// Metadata only. Also list inactive services and temporary keys so the DM
    /// can inspect or remove them without changing the form.
    pub fn saved_services(&self) -> Vec<KeyRemoval> {
        let mut rows = Vec::new();
        for slot in [KeySlot::Speech, KeySlot::Llm] {
            let field = self.key(slot);
            let busy = field.writing();
            for entry in &field.services {
                rows.extend(self.key_action(slot, Some((&entry.service, &entry.state)), busy));
            }
            rows.extend(self.key_action(slot, None, busy));
        }
        rows
    }

    /// A key with a visible field already has actions there.
    pub fn other_keys(&self) -> Vec<KeyRemoval> {
        let speech = self.draft.key_service(KeySlot::Speech);
        let text = self.draft.key_service(KeySlot::Llm);
        self.saved_services()
            .into_iter()
            .filter(|row| {
                let current = match row.slot {
                    KeySlot::Speech => &speech,
                    KeySlot::Llm if self.uses_codex() => return true,
                    KeySlot::Llm => &text,
                };
                row.owner.is_some() && &row.owner != current
            })
            .collect()
    }

    pub fn retry_other_key(&mut self, row: &KeyRemoval) {
        if row.temporary
            && row.pending.is_none()
            && self.removal(row.slot, row.owner.as_ref()).as_ref() == Some(row)
            && let Some(owner) = &row.owner
        {
            self.retry_held(owner);
        }
    }

    pub fn service_check(&self, slot: KeySlot) -> ServiceCheck<'_> {
        match &self.key(slot).directory {
            Directory::Ready => ServiceCheck::Ready,
            Directory::Checking(_) => ServiceCheck::Busy("Checking saved keys…"),
            Directory::RemovingUnbound(_) => ServiceCheck::Busy("Removing the key…"),
            Directory::Unavailable(error) => ServiceCheck::Unavailable(error),
        }
    }

    /// One key's row, with the results for the service shown by the form.
    pub fn key_view(&self, slot: KeySlot) -> KeyView {
        let field = self.key(slot);
        let owner = self.draft.key_service(slot);
        let state = owner.as_ref().and_then(|owner| field.find(owner));
        let fits = matches!(
            state,
            Some(KeyState::Saved(_) | KeyState::Held(..) | KeyState::Saving(..))
        );
        let for_another = if state.is_none() && field.services.len() == 1 && !field.pasted() {
            let service = &field.services[0].service;
            let (provider, address) = self.draft.service(slot);
            (!super::super::is_local(address)).then(|| {
                SettingsFault::KeyForAnother {
                    owner: key_service_name(service.provider, &service.address),
                    target: key_service_name(provider, address),
                }
                .cause()
                .as_str()
                .to_owned()
            })
        } else {
            None
        };
        let (pending, not_kept) = match self.service_check(slot) {
            ServiceCheck::Busy(words) => (Some(words), None),
            ServiceCheck::Unavailable(error) => (None, Some(error.to_owned())),
            ServiceCheck::Ready => (
                state.and_then(KeyState::progress),
                state.and_then(KeyState::fault),
            ),
        };
        let remove = self
            .removal(slot, owner.as_ref())
            .or_else(|| self.removal(slot, None))
            .filter(|row| row.pending.is_none());
        KeyView {
            typing: field.typing.clone(),
            revision: field.revision,
            saved: matches!(state, Some(KeyState::Saved(_))),
            held: state.and_then(KeyState::held).is_some(),
            fits,
            remove,
            retry: match (&field.directory, state) {
                (_, Some(KeyState::Held(..))) if !field.pasted() && !field.writing() => {
                    Some("Try again")
                }
                (Directory::Unavailable(_), _) => Some("Try again"),
                _ => None,
            },
            pending,
            for_another,
            not_kept,
        }
    }

    pub fn set_key_typing(&mut self, slot: KeySlot, words: &str) {
        let field = self.field(slot);
        if field.typing == words {
            return;
        }
        field.typing.zeroize();
        field.typing = words.to_owned();
        field.edits += 1;
        self.just_saved = false;
        self.discards.owner_changed(&RecordingForm);
    }

    /// Edits from an input replaced by a change of service no longer belong here.
    pub fn edit_key(&mut self, slot: KeySlot, revision: u64, words: &str) {
        if self.key(slot).revision == revision {
            self.set_key_typing(slot, words);
        }
    }

    pub fn key_target(&self, slot: KeySlot) -> Option<KeyTarget> {
        self.saved.key_service(slot).map(KeyTarget)
    }

    pub fn key_mismatch(&self, slot: KeySlot) -> Option<String> {
        let target = &self.focus_key.as_ref()?.0;
        if target.slot != slot || target.matches(slot, &self.draft) {
            return None;
        }
        let name = key_service_name(target.provider, &target.address);
        Some(format!(
            "The recording needs a key for {name}. Your draft uses a different service. Check the service before pasting a key."
        ))
    }

    /// Only the requested service takes the keyboard after a missing-key link.
    pub fn take_focus_key(&mut self, slot: KeySlot) -> bool {
        self.focus_key
            .take_if(|key| key.0.matches(slot, &self.draft))
            .is_some()
    }

    pub fn retry_key(&mut self, slot: KeySlot) {
        if matches!(self.key(slot).directory, Directory::Unavailable(_)) {
            self.field(slot).edits += 1;
            self.check_keys(slot);
        } else if !self.key(slot).pasted()
            && let Some(owner) = self.draft.key_service(slot)
        {
            self.retry_held(&owner);
        }
    }

    fn retry_held(&mut self, owner: &KeyService) {
        let slot = owner.slot;
        if !self.key(slot).writing()
            && let Some(KeyState::Held(_, key, _)) = self.key(slot).find(owner)
        {
            let key = key.clone();
            self.field(slot).edits += 1;
            self.start_saving(key);
        }
    }

    pub fn confirm_removal(&mut self, removal: &KeyRemoval) {
        let slot = removal.slot;
        if removal.pending.is_some()
            || self.removal(slot, removal.owner.as_ref()).as_ref() != Some(removal)
        {
            return;
        }
        let vault = self.vault.clone();
        self.field(slot).edits += 1;
        let Some(owner) = &removal.owner else {
            self.field(slot).directory =
                Directory::RemovingUnbound(key_task(&self.wake, move || {
                    vault.forget_unbound(slot)
                }));
            return;
        };
        let field = self.field(slot);
        if field.submitted.as_ref() == Some(owner) {
            field.submitted = None;
        }
        if removal.temporary {
            if let Some(previous) = field.find(owner).and_then(KeyState::stamp) {
                field.put(owner.clone(), KeyState::Saved(previous));
            } else {
                field.services.retain(|entry| &entry.service != owner);
            }
        } else if let Some(stamp) = field.find(owner).and_then(KeyState::stamp) {
            let removing = owner.clone();
            let rx = key_task(&self.wake, move || vault.forget(&removing, stamp));
            self.field(slot)
                .put(owner.clone(), KeyState::Removing(stamp, rx));
        }
    }

    /// The tab's footer (`messages`), as plain lines.
    pub fn footer_lines(&self) -> Vec<PlainLine<Press>> {
        let frame = crate::design::outcome::PaneFrame::new();
        self.messages(&frame).into_plain()
    }
}
