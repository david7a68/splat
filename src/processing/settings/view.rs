//! The recording settings' reads and acts, free of any toolkit, for the GPUI tab
//! (`src/gui/pages/settings/recording.rs`).
use super::{
    KeySlot, LLM_CHOICES, OTHER_SERVICE, ProcessingSettings, Provider, Reply, SPEECH_CHOICES,
    SettingsFault, Text, key_service_name,
};
use crate::credentials;
use crate::design::outcome::{Fault as _, plain::PlainLine};
use crate::recording::Probe;
use crate::state_context::StateContext;
use zeroize::{Zeroize as _, Zeroizing};

/// Which text setting a page edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    SpeechUrl,
    SpeechModel,
    LlmUrl,
    LlmModel,
}

/// Which of the two prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Clean,
    Review,
}

impl crate::design::results::Owner for Prompt {
    type Scope = ();
    fn scope(&self) -> &() {
        &()
    }
}

/// A `Reset` of an instruction: the DM's words it replaced.
pub struct PromptReset {
    prompt: Prompt,
    words: String,
}

impl crate::design::results::Kept for PromptReset {
    type Owner = Prompt;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends {
        // The DM's edit of the same instruction (`set_prompt`).
        owner_changed: crate::design::results::OwnerChanged::Ends,
        disk_changed: crate::design::results::DiskChanged::Stays,
        press: crate::design::results::Press::Undo,
    };
    fn owner(&self) -> Prompt {
        self.prompt
    }
}

impl PromptReset {
    /// `First pass instructions are Splat’s own again.` with `Undo change to first pass
    /// instructions`.
    pub(super) fn outcome(&self) -> crate::design::outcome::KeptOutcome<Prompt> {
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
            UndoStep::of(Verb::Change, object).pressed_as(self.prompt),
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

/// One API key's row, as a page shows it.
pub struct KeyView {
    pub typing: String,
    pub saved: bool,
    pub held: bool,
    pub fits: bool,
    /// `Remove speech key (OpenAI)`.
    pub remove: String,
    /// The key saved for another service, in words.
    pub for_another: Option<String>,
    /// The keyring's words when it did not keep or remove the key.
    pub not_kept: Option<String>,
}

impl From<Setting> for Text {
    fn from(setting: Setting) -> Self {
        match setting {
            Setting::SpeechUrl => Self::SpeechUrl,
            Setting::SpeechModel => Self::SpeechModel,
            Setting::LlmUrl => Self::LlmUrl,
            Setting::LlmModel => Self::LlmModel,
        }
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
                    "Records with {}, as 16 kHz mono WAV in the campaign folder.",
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

    /// The DM chose an input (`None`: the system default).
    pub fn set_input(&mut self, input: Option<String>) {
        if self.draft.input != input {
            self.draft.input = input;
            self.just_saved = false;
        }
    }

    /// The service names a choice lists, and the one chosen now.
    pub fn speech_services(&self) -> (Vec<&'static str>, &'static str) {
        let current = SPEECH_CHOICES
            .iter()
            .find(|(_, url, _)| self.draft.speech_url == *url)
            .map_or(OTHER_SERVICE, |(name, ..)| name);
        let mut names: Vec<_> = SPEECH_CHOICES.iter().map(|(name, ..)| *name).collect();
        names.push(OTHER_SERVICE);
        (names, current)
    }

    pub fn llm_services(&self) -> (Vec<&'static str>, &'static str) {
        let current = LLM_CHOICES
            .iter()
            .find(|(_, provider, url, _)| {
                self.draft.provider == *provider && self.draft.llm_url == *url
            })
            .map_or(OTHER_SERVICE, |(name, ..)| name);
        let mut names: Vec<_> = LLM_CHOICES.iter().map(|(name, ..)| *name).collect();
        names.push(OTHER_SERVICE);
        (names, current)
    }

    /// The DM chose a speech service: its address and model fill in.
    pub fn choose_speech_service(&mut self, chosen: &str) {
        if chosen == self.speech_services().1 {
            return;
        }
        let (url, model) = SPEECH_CHOICES
            .iter()
            .find(|(name, ..)| *name == chosen)
            .map_or(("", ""), |(_, url, model)| (*url, *model));
        self.draft.speech_url = url.to_owned();
        self.draft.speech_model = model.to_owned();
        self.just_saved = false;
    }

    /// The DM chose a transcript and summary service.
    pub fn choose_llm_service(&mut self, chosen: &str) {
        if chosen == self.llm_services().1 {
            return;
        }
        let (provider, url, model) = LLM_CHOICES
            .iter()
            .find(|(name, ..)| *name == chosen)
            .map_or(
                (Provider::OpenAiCompatible, "", ""),
                |(_, provider, url, model)| (*provider, *url, *model),
            );
        self.draft.provider = provider;
        self.draft.llm_url = url.to_owned();
        self.draft.llm_model = model.to_owned();
        self.just_saved = false;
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
        match Text::from(setting) {
            Text::SpeechUrl => &self.draft.speech_url,
            Text::SpeechModel => &self.draft.speech_model,
            Text::LlmUrl => &self.draft.llm_url,
            Text::LlmModel => &self.draft.llm_model,
        }
    }

    /// An edit of a text setting changes the draft.
    pub fn set_setting(&mut self, setting: Setting, words: &str) {
        let value = match Text::from(setting) {
            Text::SpeechUrl => &mut self.draft.speech_url,
            Text::SpeechModel => &mut self.draft.speech_model,
            Text::LlmUrl => &mut self.draft.llm_url,
            Text::LlmModel => &mut self.draft.llm_model,
        };
        if value != words {
            *value = words.to_owned();
            self.just_saved = false;
        }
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

    fn prompt_mut(&mut self, prompt: Prompt) -> &mut String {
        match prompt {
            Prompt::Clean => &mut self.draft.clean_prompt,
            Prompt::Review => &mut self.draft.review_prompt,
        }
    }

    /// The one edit of an instruction in the draft: true when its words changed.
    fn write_prompt(&mut self, prompt: Prompt, words: &str) -> bool {
        let value = self.prompt_mut(prompt);
        if value == words {
            return false;
        }
        *value = words.to_owned();
        self.just_saved = false;
        true
    }

    /// `Reset`: Splat's own instruction comes back in the draft, and the DM's words wait in a
    /// result with Undo.
    pub fn reset_prompt(&mut self, prompt: Prompt) {
        let words = self.prompt(prompt).to_owned();
        if self.write_prompt(prompt, &Self::default_prompt(prompt)) {
            self.prompt_resets.record(PromptReset { prompt, words });
        }
    }

    /// A press in the tab's footer: `Undo change to … instructions` puts the DM's words back
    /// in the draft.
    pub fn footer_press(&mut self, press: crate::design::outcome::Press<Prompt>) {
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

    /// The form differs from the saved settings: its save row says `Unsaved`, the rail names
    /// the draft, and closing the window asks first.
    pub fn settings_unsaved(&self) -> bool {
        self.draft != self.config
    }

    /// The form's save row (`kit::SaveRow`): its state from the draft, the last Save and its
    /// failure.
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
        state
    }

    /// `Save settings` (or Ctrl+S): the one write of the form. An outside change of the file
    /// keeps its words and the form's changes on top of them (`read_again_under_draft`).
    pub fn save_settings(&mut self) {
        if !self.settings_unsaved() {
            return;
        }
        let draft = self.draft.clone();
        if self.write_settings(&draft).is_ok() {
            self.config = draft;
            self.just_saved = true;
        }
    }

    /// `Discard`: the saved settings come back in the form, and the Resets' results end.
    pub fn discard_settings(&mut self) {
        self.draft = self.config.clone();
        self.just_saved = false;
        self.save_error = None;
        for prompt in [Prompt::Clean, Prompt::Review] {
            self.prompt_resets.owner_changed(&prompt);
        }
    }

    /// One key's row.
    pub fn key_view(&mut self, slot: KeySlot) -> KeyView {
        // The form's service: a key is for the service the DM sees.
        let fits = match slot {
            KeySlot::Speech => self.draft.speech_key_fits(),
            KeySlot::Llm => self.draft.llm_key_fits(),
        };
        let saved_for = match slot {
            KeySlot::Speech => &self.draft.speech_key_for,
            KeySlot::Llm => &self.draft.llm_key_for,
        };
        let owner = key_service_name(saved_for).to_owned();
        let target = key_service_name(match slot {
            KeySlot::Speech => &self.draft.speech_url,
            KeySlot::Llm => &self.draft.llm_url,
        })
        .to_owned();
        let slot_word = if slot == KeySlot::Speech {
            "speech"
        } else {
            "transcript and summary"
        };
        let held = self.held(slot).is_some();
        let field = self.field(slot);
        let saved = field.saved;
        let for_another = ((saved || held) && !fits).then(|| {
            SettingsFault::KeyForAnother {
                owner: &owner,
                target: &target,
            }
            .cause()
            .as_str()
            .to_owned()
        });
        let not_kept = field
            .error
            .as_deref()
            .map(|error| SettingsFault::KeyNotKept(error).cause().as_str().to_owned());
        KeyView {
            typing: field.typing.clone(),
            saved,
            held,
            fits,
            remove: format!("Remove {slot_word} key ({owner})"),
            for_another,
            not_kept,
        }
    }

    pub fn set_key_typing(&mut self, slot: KeySlot, words: &str) {
        let field = self.field(slot);
        field.typing.zeroize();
        field.typing = words.to_owned();
    }

    /// The speech key field asked for the keyboard (once, from a session's notice).
    pub fn take_focus_speech_key(&mut self) -> bool {
        std::mem::take(&mut self.focus_speech_key)
    }

    /// `Save key`: a key is its own small form with its own Save. It is for the service the
    /// form shows; the key is usable at once and saves to the keyring in the background.
    pub fn save_key(&mut self, slot: KeySlot, ctx: &StateContext) {
        let mut saved = self.config.clone();
        match slot {
            KeySlot::Speech => {
                self.draft.speech_key_for = self.draft.speech_url.clone();
                saved.speech_key_for = self.draft.speech_url.clone();
            }
            KeySlot::Llm => {
                self.draft.llm_key_for = self.draft.llm_url.clone();
                saved.llm_key_for = self.draft.llm_url.clone();
            }
        }
        if self.write_settings(&saved).is_ok() {
            self.config = saved;
        }
        let key = Zeroizing::new(self.field(slot).typing.trim().to_owned());
        self.field(slot).typing.zeroize();
        self.field(slot).typing.clear();
        // Usable at once, even if the keyring is locked.
        *self.held(slot) = Some(key.clone());
        if let Some(tx) = self.replies.as_ref().map(|(tx, _)| tx.clone()) {
            let ctx = ctx.waker();
            credentials::in_background(move || {
                let result = credentials::save_key(slot, &key);
                let _ = tx.send(Reply::Saved(slot, result));
                ctx.request_repaint();
            });
        }
    }

    /// `Remove … key`.
    pub fn remove_key(&mut self, slot: KeySlot, ctx: &StateContext) {
        *self.held(slot) = None;
        if let Some(tx) = self.replies.as_ref().map(|(tx, _)| tx.clone()) {
            let ctx = ctx.waker();
            credentials::in_background(move || {
                let result = credentials::forget_key(slot);
                let _ = tx.send(Reply::Forgot(slot, result));
                ctx.request_repaint();
            });
        }
    }

    /// The tab's footer (`messages`), as plain lines.
    pub fn footer_lines(&self) -> Vec<PlainLine<Prompt>> {
        let frame = crate::design::outcome::PaneFrame::new();
        self.messages(&frame).into_plain()
    }
}
