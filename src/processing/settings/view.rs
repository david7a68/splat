//! The recording settings' reads and acts, free of any toolkit, for the GPUI tab
//! (`src/gui/pages/settings/recording.rs`).
pub use super::super::Setting;
use super::{
    Config, KeySlot, KeyState, LLM_CHOICES, OPENAI_COMPATIBLE, OTHER_SERVICE, Preset,
    ProcessingKey, ProcessingSettings, Provider, SPEECH_CHOICES, SettingsFault, key_service_name,
};
use crate::credentials;
use crate::design::outcome::{Fault as _, plain::PlainLine};
use crate::recording::Probe;
use crate::state_context::StateContext;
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
                "Recording and processing changes discarded."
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
    /// None installed (the footer says so).
    None,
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
    revision: u64,
    pub label: String,
    pub temporary: bool,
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
    pub blocked: Option<&'static str>,
    /// The key saved for another service, in words.
    pub for_another: Option<String>,
    /// The keyring's words when it did not keep or remove the key.
    pub not_kept: Option<String>,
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
            Some(Probe { tool: None, .. }) => Recorder::None,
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
        if chosen == self.selected_service(slot) {
            return;
        }
        let (_, provider, url, model) = presets(slot)
            .iter()
            .find(|(name, ..)| *name == chosen)
            .copied()
            .unwrap_or((OTHER_SERVICE, OPENAI_COMPATIBLE, "", ""));
        self.edit(|draft| match slot {
            KeySlot::Speech => {
                draft.speech_url = url.to_owned();
                draft.speech_model = model.to_owned();
            }
            KeySlot::Llm => {
                draft.provider = provider;
                draft.llm_url = url.to_owned();
                draft.llm_model = model.to_owned();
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
        self.draft != self.saved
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
        if self.just_saved && !changed {
            state = state.just_saved();
        }
        if changed && self.save_error.is_some() {
            state = state.not_saved();
        }
        if let Some(why) = self.file_wait() {
            state = state.waits(why);
        }
        state
    }

    /// `Save settings` (or Ctrl+S): the one write of the form, while it has changes.
    pub fn save_settings(&mut self) {
        if self.settings_unsaved() {
            self.save_settings_now();
        }
    }

    /// Write the form. Nothing is written unless the file is in step (`write_settings`).
    pub(super) fn save_settings_now(&mut self) {
        if let Ok(draft) = self.write_settings(|settings| Some(settings.draft.clone())) {
            self.saved = draft;
            self.just_saved = true;
            self.discards.owner_changed(&RecordingForm);
        }
    }

    /// `Discard`: the saved settings come back in the form, and the dropped draft waits in a
    /// result with Undo. The Resets' results end.
    pub fn discard_settings(&mut self) {
        let draft = std::mem::replace(&mut self.draft, self.saved.clone());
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

    /// One key's row. Only the keyring entry or held value names its owner.
    pub fn key_view(&self, slot: KeySlot) -> KeyView {
        let field = self.key(slot);
        let state = &field.state;
        let service = state.service();
        let fits = service.is_some_and(|service| service.matches(slot, &self.draft));
        let for_another = service.filter(|_| !fits).map(|service| {
            let (provider, address) = self.draft.service(slot);
            SettingsFault::KeyForAnother {
                owner: key_service_name(service.provider, &service.address),
                target: key_service_name(provider, address),
            }
            .cause()
            .as_str()
            .to_owned()
        });
        let pending = match state {
            KeyState::Checking(_) => Some("Checking the key…"),
            KeyState::Saving(..) => Some("Saving the key…"),
            KeyState::Removing(..) => Some("Removing the key…"),
            _ => None,
        };
        let not_kept = match state {
            KeyState::Held(_, error) => {
                Some(SettingsFault::KeyNotKept(error).cause().as_str().to_owned())
            }
            KeyState::Unavailable(error) => Some(error.clone()),
            KeyState::RemoveFailed(_, error) => Some(format!(
                "{error} The key may still be saved. Try removing it again."
            )),
            _ => None,
        };
        let slot_word = match slot {
            KeySlot::Speech => "speech",
            KeySlot::Llm => "transcript and summary",
        };
        let remove = match state {
            KeyState::Empty
            | KeyState::Checking(_)
            | KeyState::Saving(..)
            | KeyState::Removing(..) => None,
            _ => {
                let owner = match state {
                    KeyState::RemoveFailed(owner, _) => owner.as_ref(),
                    _ => service,
                }
                .map_or("unknown service", |service| {
                    key_service_name(service.provider, &service.address)
                });
                Some(KeyRemoval {
                    slot,
                    revision: field.revision,
                    label: format!("Remove {slot_word} key ({owner})"),
                    temporary: matches!(state, KeyState::Held(..)),
                })
            }
        };
        let blocked = pending.or_else(|| {
            if field.typing.trim().is_empty() {
                Some("Paste a key first.")
            } else if self.draft.key_service(slot).is_none() {
                Some("Enter a valid service address first.")
            } else {
                None
            }
        });
        KeyView {
            typing: field.typing.clone(),
            revision: field.revision,
            saved: matches!(state, KeyState::Saved(_)),
            held: state.held().is_some(),
            fits,
            remove,
            retry: match state {
                KeyState::Held(..) if fits && field.typing.is_empty() => Some("Retry saving"),
                KeyState::Unavailable(_) => Some("Check again"),
                _ => None,
            },
            pending,
            blocked,
            for_another,
            not_kept,
        }
    }

    pub fn set_key_typing(&mut self, slot: KeySlot, words: &str) {
        let field = self.field(slot);
        field.typing.zeroize();
        field.typing = words.to_owned();
    }

    /// Edits from an input replaced by a change of service no longer belong here.
    pub fn edit_key(&mut self, slot: KeySlot, revision: u64, words: &str) {
        if self.key(slot).revision == revision {
            self.set_key_typing(slot, words);
        }
    }

    /// The speech key field asked for the keyboard (once, from a session's notice).
    pub fn take_focus_speech_key(&mut self) -> bool {
        std::mem::take(&mut self.focus_speech_key)
    }

    /// Save only for the service shown at the press. An outside change can
    /// replace the draft during the settings write. Stop before retrying then.
    pub fn save_key(&mut self, slot: KeySlot, ctx: &StateContext) {
        let field = self.key(slot);
        if field.state.writing() || field.typing.trim().is_empty() {
            return;
        }
        let Some(service) = self.draft.key_service(slot) else {
            return;
        };
        let revision = field.revision;
        let written = self.write_settings(|settings| {
            if settings.key(slot).revision != revision {
                return None;
            }
            let mut saved = settings.saved.clone();
            match slot {
                KeySlot::Speech => saved.speech_key_for = service.address.clone(),
                KeySlot::Llm => saved.llm_key_for = service.address.clone(),
            }
            Some(saved)
        });
        let Ok(saved) = written else { return };
        self.saved = saved;
        match slot {
            KeySlot::Speech => self.draft.speech_key_for = service.address.clone(),
            KeySlot::Llm => self.draft.llm_key_for = service.address.clone(),
        }
        let field = self.field(slot);
        let key = ProcessingKey::new(service, field.typing.trim());
        field.clear();
        field.state = Self::saving_key(key, ctx);
    }

    fn saving_key(key: ProcessingKey, ctx: &StateContext) -> KeyState {
        KeyState::Saving(
            key.clone(),
            KeyState::task(ctx, move || credentials::save_key(&key)),
        )
    }

    pub fn retry_key(&mut self, slot: KeySlot, ctx: &StateContext) {
        if self.key_view(slot).retry.is_none() {
            return;
        }
        let field = self.field(slot);
        field.revision += 1;
        field.state = match &field.state {
            KeyState::Held(key, _) => Self::saving_key(key.clone(), ctx),
            KeyState::Unavailable(_) => KeyState::check(slot, ctx),
            _ => return,
        };
    }

    pub fn confirm_removal(&mut self, removal: &KeyRemoval, ctx: &StateContext) {
        if self.key_view(removal.slot).remove.as_ref() == Some(removal) {
            self.remove_key(removal.slot, ctx);
        }
    }

    /// Removing a temporary key must not delete an older, different key
    /// that might still be in the keyring after a failed replacement.
    pub(super) fn remove_key(&mut self, slot: KeySlot, ctx: &StateContext) {
        let field = self.field(slot);
        field.revision += 1;
        let owner = match &field.state {
            KeyState::Held(..) => {
                field.state = KeyState::check(slot, ctx);
                return;
            }
            KeyState::Saved(owner) => Some(owner.clone()),
            KeyState::RemoveFailed(owner, _) => owner.clone(),
            KeyState::Unavailable(_) => None,
            _ => return,
        };
        field.state = KeyState::Removing(
            owner,
            KeyState::task(ctx, move || credentials::forget_key(slot)),
        );
    }

    /// The tab's footer (`messages`), as plain lines.
    pub fn footer_lines(&self) -> Vec<PlainLine<Press>> {
        let frame = crate::design::outcome::PaneFrame::new();
        self.messages(&frame).into_plain()
    }
}
