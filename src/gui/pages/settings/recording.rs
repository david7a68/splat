//! Settings → Recording and processing: the recorder
//! and its input, the speech service, the transcript and summary service with their keys, and
//! the two prompts; the tab's notices in its footer.
use crate::credentials::KeySlot;
use crate::gui::kit::{self, Button, Dropdown, Message, Pane, TextEditor, TextField, Tone};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{FORM_WIDTH, L, S, SCROLL_BAR_WIDTH, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::processing::settings::view::{
    ChangeService, KeyRemoval, KeyReplacement, KeyRetry, Press, Prompt, Recorder, ServiceCheck,
    ServiceChoice, ServiceEdit, Setting,
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

/// The tab's own GPUI state.
#[derive(Default)]
pub struct State {
    /// `Transcript and summary instructions` is open.
    pub(crate) prompts_open: bool,
    services_open: bool,
    reveal_key: bool,
    focus_setting: Option<Setting>,
    edited_key: Option<KeySlot>,
    pub(super) shown: bool,
    dialog: Option<Dialog>,
}

impl State {
    pub(crate) fn resume_key(&mut self) {
        self.services_open = true;
        self.reveal_key = true;
    }
}

enum Dialog {
    Discard,
    Replace(KeyReplacement),
    ChangeService(ChangeService),
    Remove(KeyRemoval),
    Compare {
        title: String,
        sides: [gpui::SharedString; 2],
        view: Comparison,
    },
}

enum Comparison {
    Differences,
    Select,
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if !root.pages.settings.recording.shown {
        root.app.processing.look_again();
        kit::refresh_next_frame(window);
    }
    let lines = root.app.processing.footer_lines();
    let state = root.app.processing.settings_state();
    let save = kit::SaveRow::new(crate::SettingsForm::Recording, "Save settings", &state)
        .key(root.pages.save.on_page())
        .on_save(cx.listener(|root, _, _, cx| {
            save(root);
            cx.notify();
        }))
        .on_discard(cx.listener(|root, _, _, cx| {
            if root.app.processing.pasted_keys() {
                root.pages.settings.recording.dialog = Some(Dialog::Discard);
            } else {
                root.app.processing.discard_settings();
            }
            cx.notify();
        }));
    let needed = (state.word() == crate::design::save_row::SaveWord::Saved)
        .then(|| {
            [
                (Setting::SpeechUrl, "Speech address needed"),
                (Setting::SpeechModel, "Speech model needed"),
                (Setting::LlmUrl, "Transcript and summary address needed"),
                (Setting::LlmModel, "Transcript and summary model needed"),
            ]
            .into_iter()
            .find(|(field, _)| {
                (*field != Setting::LlmUrl || !root.app.processing.uses_codex())
                    && root.app.processing.setting_is_blank(*field)
            })
        })
        .flatten();
    let privacy = kit::help(
        "Splat sends nothing until you choose Process. Save settings includes any keys you paste.",
    );
    let header = kit::v_flex()
        .flex_none()
        .pt(XS)
        .pr(SCROLL_BAR_WIDTH)
        .gap(XS)
        .child(
            kit::v_flex()
                .max_w(kit::FormLayout::header_width())
                .child(save),
        )
        .child(
            kit::wrapping_row()
                .gap(S)
                .children(needed.map(|(field, words)| {
                    kit::Link::new("recording-missing", words)
                        .small()
                        .on_click(kit::clicked(cx, move |root| {
                            root.pages.settings.recording.focus_setting = Some(field);
                        }))
                }))
                .child(privacy),
        )
        .child(kit::rule());
    let scope = kit::UndoScope::new("recording-settings");
    let layout = kit::FormLayout::new(root.page_width(window, cx));
    let rows = (f32::from(window.viewport_size().height) / f32::from(Type::Body.line_px()) / 4.)
        .floor() as usize;
    let services = kit::v_flex()
        .child(input_section(root, cx))
        .child(kit::FormLayout::pair(
            service_section(root, KeySlot::Speech, window, cx),
            service_section(root, KeySlot::Llm, window, cx),
        ));
    let instructions = prompts(root, rows.max(6), cx);
    let instructions = super::revealed(
        root,
        super::Reveal::Instructions,
        instructions.into_any_element(),
    );
    let form = layout.with_instructions(services, instructions);
    let keys = saved_services(root, cx);
    let keys = super::revealed(root, super::Reveal::SavedKeys, keys.into_any_element());
    let pane = Pane::form("recording-settings", &scope)
        .header(header)
        .child(kit::v_flex().pr(S).child(form).child(keys));
    root.pages.settings.recording.focus_setting = None;
    root.pages.settings.recording.reveal_key = false;
    root.pages.settings.recording.edited_key = None;
    root.pages.settings.recording.shown = true;
    let footer = kit::messages::lines(
        "recording-settings-footer",
        &scope,
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            if press.id == Press::Compare {
                root.pages.settings.recording.dialog =
                    root.app
                        .processing
                        .comparison()
                        .map(|(title, words)| Dialog::Compare {
                            title,
                            sides: words.map(Into::into),
                            view: Comparison::Differences,
                        });
            } else {
                root.app.processing.footer_press(press);
                show_replacement(root);
            }
            cx.notify();
        }),
    );
    div()
        .size_full()
        .pl(S)
        .child(pane.messages(footer))
        .children(dialog(root, window, cx))
        .into_any_element()
}

fn close_dialog(root: &mut SplatRoot) {
    root.pages.settings.recording.dialog = None;
}

fn dialog(
    root: &SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let content = match root.pages.settings.recording.dialog.as_ref()? {
        Dialog::Discard => discard_dialog(cx),
        Dialog::ChangeService(change) => {
            let service = match change.slot() {
                KeySlot::Speech => "speech",
                KeySlot::Llm => "transcript and summary",
            };
            let confirmed = change.clone();
            kit::Dialog::new("change-service", format!("Discard the pasted {service} key?"))
                .child(kit::body_text("Changing the service or address clears this key. You will need to paste it again. Saved keys stay on this computer."))
                .action(super::Keep::Key.button("keep-service-key")
                    .on_click(kit::clicked(cx, close_dialog)))
                .action(Button::destructive("change-service-confirm", "Discard key and change")
                    .on_click(kit::clicked(cx, move |root| {
                        if matches!(&root.pages.settings.recording.dialog, Some(Dialog::ChangeService(pending)) if pending == &confirmed) {
                            close_dialog(root);
                            root.app.processing.confirm_service(confirmed.clone());
                        }
                    })))
        }
        Dialog::Replace(replacement) => replace_dialog(replacement.clone(), cx),
        Dialog::Remove(removal) => remove_dialog(removal.clone(), cx),
        Dialog::Compare {
            title,
            sides: [mine, file],
            view,
        } => {
            use crate::gui::theme::{DIALOG_INSET, READER_MEASURE};
            let height = (window.viewport_size().height - DIALOG_INSET * 2.0) * 0.65;
            let body = match view {
                Comparison::Differences => {
                    kit::DraftComparison::new("recording-diff", mine.clone(), file.clone())
                        .headings("Your draft", "In the file")
                        .into_any_element()
                }
                Comparison::Select => {
                    let side =
                        |id: &'static str, label: &'static str, words: &gpui::SharedString| {
                            kit::v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(XS)
                                .child(kit::label(label, 0))
                                .child(
                                    TextEditor::new(id, words.clone())
                                        .name(label)
                                        .read_only(true)
                                        .fill(),
                                )
                        };
                    kit::flex_row()
                        .size_full()
                        .gap(S)
                        .child(side("recording-draft", "Your draft", mine))
                        .child(side("recording-file", "In the file", file))
                        .into_any_element()
                }
            };
            let toggle = match view {
                Comparison::Differences => "Select text",
                Comparison::Select => "Show differences",
            };
            let choice = |id| {
                kit::clicked(cx, move |root| {
                    close_dialog(root);
                    root.app
                        .processing
                        .footer_press(crate::design::outcome::Press { id, ticket: None });
                })
            };
            kit::Dialog::new("recording-comparison", title.clone())
                .wide((READER_MEASURE + L + S + SCROLL_BAR_WIDTH) * 2.0)
                .child(kit::button::toolbar(
                    Button::quiet("recording-view", toggle).on_click(kit::clicked(cx, |root| {
                        if let Some(Dialog::Compare { view, .. }) =
                            &mut root.pages.settings.recording.dialog
                        {
                            *view = match view {
                                Comparison::Differences => Comparison::Select,
                                Comparison::Select => Comparison::Differences,
                            }
                        }
                    })),
                ))
                .child(kit::target(
                    div().h(height).w_full().child(body),
                    "Recording comparison",
                ))
                .action(
                    Button::secondary("close-comparison", "Close")
                        .on_click(kit::clicked(cx, close_dialog)),
                )
                .action(
                    Button::secondary("comparison-keep", "Keep mine")
                        .on_click(choice(Press::KeepMine)),
                )
                .action(
                    Button::destructive("comparison-use", "Use the file’s words")
                        .on_click(choice(Press::UseFile)),
                )
        }
    };
    Some(
        content
            .on_escape(super::act(cx, |root, _, cx| {
                close_dialog(root);
                cx.notify();
            }))
            .present(window, cx),
    )
}

/// Enter in a key field, Ctrl+S and the button share one preflight. Repairing a missing
/// settings file can ask for this confirmation too.
pub(super) fn save(root: &mut SplatRoot) {
    if root.pages.settings.recording.dialog.is_none() {
        root.app.processing.save_settings();
        show_replacement(root);
    }
}

fn show_replacement(root: &mut SplatRoot) {
    if let Some(keys) = root.app.processing.take_replacement() {
        root.pages.settings.recording.dialog = Some(Dialog::Replace(keys));
    }
}

fn discard_dialog(cx: &mut Context<SplatRoot>) -> kit::Dialog {
    kit::Dialog::new("discard-processing-keys", "Discard these changes?")
        .child(kit::body_text(
            "You will need to paste the keys again. Saved keys stay on this computer.",
        ))
        .action(
            Button::destructive("discard-keys-confirm", "Discard changes").on_click(kit::clicked(
                cx,
                |root| {
                    if matches!(root.pages.settings.recording.dialog, Some(Dialog::Discard)) {
                        close_dialog(root);
                        root.app.processing.discard_settings();
                    }
                },
            )),
        )
        .action(
            super::Keep::Changes
                .button("discard-keys-cancel")
                .on_click(kit::clicked(cx, close_dialog)),
        )
}

fn replace_dialog(replacement: KeyReplacement, cx: &mut Context<SplatRoot>) -> kit::Dialog {
    let (title, keep) = if replacement.keys.len() == 1 {
        ("Replace this key?", super::Keep::Key)
    } else {
        ("Replace these keys?", super::Keep::SavedKeys)
    };
    let mut dialog = kit::Dialog::new("replace-processing-keys", title)
        .child(kit::body_text("You cannot undo a replacement."));
    for key in &replacement.keys {
        dialog = dialog.child(kit::body_text(format!(
            "{} · {}",
            key.description, key.detail
        )));
    }
    dialog.action(Button::destructive("replace-keys-confirm", "Replace and save")
            .on_click(kit::clicked(cx, move |root| {
                if matches!(&root.pages.settings.recording.dialog, Some(Dialog::Replace(pending)) if pending == &replacement) {
                    close_dialog(root);
                    root.app.processing.confirm_replacement(&replacement);
                }
            })))
        .action(keep.button("replace-keys-cancel")
            .on_click(kit::clicked(cx, close_dialog)))
}

/// Keep the list available even for a service that no longer has a field, such
/// as a text service after switching to Codex. Only metadata crosses this boundary.
fn saved_services(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> kit::QuietSection {
    let open = root.pages.settings.recording.services_open;
    let mut section = kit::QuietSection::new("saved-services", "Saved keys")
        .open(open)
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.recording.services_open = *open;
            root.pages.settings.reveal = open.then_some(super::Reveal::SavedKeys);
        }));
    if !open {
        return section;
    }
    let mut complete = true;
    for (slot, name, retry) in [
        (KeySlot::Speech, "Speech", "check-saved-speech"),
        (KeySlot::Llm, "Transcript and summary", "check-saved-text"),
    ] {
        match root.app.processing.service_check(slot) {
            ServiceCheck::Ready => continue,
            ServiceCheck::Busy(words) => {
                section = section.child(kit::secondary_text(format!("{name} · {words}")));
            }
            ServiceCheck::Unavailable(error) => {
                section = section.child(
                    Message::new(Tone::Error, format!("{name} · {error}"))
                        .small()
                        .action(
                            Button::secondary(retry, "Try again")
                                .name(format!("Try again for {name} saved keys"))
                                .on_click(kit::clicked(cx, move |root| {
                                    root.app.processing.retry_key(&KeyRetry::Directory(slot))
                                })),
                        ),
                );
            }
        }
        complete = false;
    }
    let rows = root.app.processing.other_keys();
    if rows.is_empty() && complete {
        section = section.child(kit::help("No other saved keys."));
    }
    for (at, row) in rows.into_iter().enumerate() {
        let mut detail = kit::v_flex()
            .gap(XS)
            .child(kit::body_text(row.description.clone()))
            .child(kit::secondary_text(row.detail.clone()));
        if let Some(error) = &row.error {
            detail = detail.child(Message::new(Tone::Error, error.clone()).small());
        }
        if let Some(words) = row.pending {
            detail = detail.child(kit::secondary_text(words));
        }
        let mut actions = Vec::new();
        if row.temporary {
            let retry = KeyRetry::Save(row.clone());
            actions.push(
                Button::secondary(format!("saved-service-retry-{at}"), retry.label())
                    .name(format!("Try again: {}", row.description))
                    .blocked(row.pending)
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.processing.retry_key(&retry);
                    })),
            );
        }
        let reveal = row.temporary && std::mem::take(&mut root.pages.settings.recording.reveal_key);
        let action = Button::quiet(
            format!("saved-service-remove-{at}"),
            if row.temporary {
                "Remove temporary key"
            } else {
                "Remove key"
            },
        )
        .name(format!("{}: Saved keys", row.label))
        .blocked(row.pending)
        .on_click(kit::clicked(cx, move |root| {
            root.pages.settings.recording.dialog = Some(Dialog::Remove(row.clone()));
        }));
        actions.push(action);
        section = section.child(kit::reveal::revealed(
            kit::FormLayout::pair(detail, kit::button::line(actions))
                .items_center()
                .py(S),
            reveal.then_some(kit::reveal::Align::Least),
        ));
    }
    section
}

fn remove_dialog(removal: KeyRemoval, cx: &mut Context<SplatRoot>) -> kit::Dialog {
    let detail = if removal.temporary {
        "Splat will forget the temporary key. An older saved key may become available again."
    } else {
        "Splat will remove this key from this computer. You will need to paste it again to use it."
    };
    kit::Dialog::new("remove-processing-key", format!("{}?", removal.label))
            .child(kit::body_text(removal.detail.clone()))
            .child(kit::body_text(detail))
            .action(
                Button::destructive("remove-key-confirm", "Remove key").on_click(kit::clicked(
                    cx,
                    move |root| {
                        if matches!(&root.pages.settings.recording.dialog, Some(Dialog::Remove(pending)) if pending == &removal) {
                            close_dialog(root);
                            root.app.processing.confirm_removal(&removal);
                        }
                    },
                )),
            )
            .action(
                super::Keep::Key.button("remove-key-cancel").on_click(kit::clicked(cx, close_dialog)),
            )
}

fn input_section(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let refresh = Button::quiet("recording-refresh", "Refresh")
        .hint("Look for recording devices again")
        .blocked(
            root.app
                .processing
                .probing()
                .then_some("Looking for recording devices."),
        )
        .on_click(kit::clicked(cx, |root| {
            root.app.processing.look_again();
        }));
    let words = root.app.processing.sound_status();
    let check = root.app.processing.tool().map(|_| {
        Button::quiet("recording-check", "Check input")
            .hint("Listen for two seconds on this computer. No audio is saved or sent.")
            .blocked(root.app.processing.sound_lock())
            .on_click(kit::clicked(cx, |root| {
                root.app.processing.check_sound(&root.ctx)
            }))
    });
    let mut column = kit::v_flex().child(
        kit::wrapping_row()
            .gap(S)
            .child(kit::group_heading("Recording", 0, false))
            .child(refresh)
            .children(check)
            .children(words.map(kit::secondary_text)),
    );
    match root.app.processing.recorder() {
        Recorder::Looking => column = column.child(kit::help("Looking for a recorder…")),
        Recorder::None(words) => column = column.child(kit::help(words)),
        Recorder::Found { help, inputs } => {
            if let Some(inputs) = inputs {
                let chosen = root.app.processing.chosen_input().map(str::to_owned);
                // `Choose input` on the session's recording asks for the keyboard here, once.
                let focus = root.app.processing.take_focus_input();
                let input =
                    Dropdown::keyed("recording_input", "Recording input", inputs, Some(chosen))
                        .focus(focus)
                        .on_select(kit::on_edit(cx, |root, value: &Option<String>| {
                            root.app.processing.set_input(value.clone());
                        }));
                column = column.child(
                    kit::field("Input", Some(help.into()), None, input)
                        .max_w(FORM_WIDTH)
                        .pb_0(),
                );
            } else {
                column = column.child(kit::help(help));
            }
        }
    }
    column.into_any_element()
}

fn edit_service(root: &mut SplatRoot, change: ServiceEdit) {
    if root.pages.settings.recording.dialog.is_none()
        && let Some(pending) = root.app.processing.edit_service(change)
    {
        root.pages.settings.recording.dialog = Some(Dialog::ChangeService(pending));
    }
}

/// A one-line setting: its caption, its field, the reason it blocks processing (directly below
/// the field, as a warning), then its help.
fn setting_field(root: &SplatRoot, setting: Setting, cx: &mut Context<SplatRoot>) -> AnyElement {
    let (label, name, reason, help) = match setting {
        Setting::SpeechUrl => ("Address", "Speech address", "Enter the address.", None),
        Setting::LlmUrl => (
            "Address",
            "Transcript and summary address",
            "Enter the address.",
            None,
        ),
        Setting::SpeechModel => (
            "Model",
            "Speech model",
            "Enter the model’s name.",
            Some(
                if root.app.processing.setting(Setting::SpeechUrl) == crate::processing::OPENAI_URL
                {
                    "The name your service gives it. For OpenAI, gpt-transcribe."
                } else {
                    "The name your service gives it."
                },
            ),
        ),
        Setting::LlmModel => (
            "Model",
            "Transcript and summary model",
            "Enter the model’s name.",
            Some("The name your service gives it."),
        ),
    };
    let value = root.app.processing.setting(setting).to_owned();
    let blocks = root.app.processing.setting_is_blank(setting);
    let field = TextField::new(name, value)
        .name(name)
        .focus(root.pages.settings.recording.focus_setting == Some(setting))
        .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
            edit_service(root, ServiceEdit::Field(setting, words.to_owned()));
        }));
    field
        .field(label, blocks.then(|| reason.into()), help.map(Into::into))
        .into_any_element()
}

fn service_section(
    root: &mut SplatRoot,
    slot: KeySlot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let processing = &root.app.processing;
    let (id, heading, name, intro, (url, model), key_label) = match slot {
        KeySlot::Speech => (
            "speech_service",
            "Speech service",
            "Speech service",
            "Turns your recording into text.",
            (Setting::SpeechUrl, Setting::SpeechModel),
            "Speech API key",
        ),
        KeySlot::Llm => (
            "llm_service",
            "Transcript and summary",
            "Transcript and summary service",
            "Checks the transcript, marks events and writes a summary.",
            (Setting::LlmUrl, Setting::LlmModel),
            "Transcript and summary API key",
        ),
    };
    let current = processing.selected_service(slot);
    let custom = (slot == KeySlot::Speech && current.custom())
        .then_some("The custom service must support the OpenAI audio/transcriptions API.");
    let mismatch = processing.key_mismatch(slot);
    let service = Dropdown::keyed(id, name, ServiceChoice::menu(slot), Some(current))
        .focus(mismatch.is_some() && !root.pages.settings.recording.shown)
        .on_select(kit::on_edit(cx, |root, choice: &ServiceChoice| {
            edit_service(root, ServiceEdit::Provider(*choice));
        }));
    let codex = slot == KeySlot::Llm && processing.uses_codex();
    let mut column = kit::v_flex()
        .child(kit::group_heading(heading, 0, false))
        .child(div().pb(S).child(kit::help(intro)))
        .child(kit::field("Service", custom.map(Into::into), None, service));
    if let Some(words) = mismatch {
        return column
            .child(
                Message::new(Tone::Warning, words).action(
                    Button::secondary(format!("{id}-keep-draft"), "Edit draft service")
                        .on_click(kit::clicked(cx, |root| root.app.processing.clear_focus())),
                ),
            )
            .into_any_element();
    }
    if !codex {
        column = column.child(setting_field(root, url, cx));
    }
    column = column.child(setting_field(root, model, cx));
    if codex {
        column = column.child(kit::help(if root.app.processing.codex_found() {
            "Uses your Codex sign-in. It cannot change your campaign files. No API key is needed here. Codex cannot take audio; the speech service turns it into text first."
        } else {
            "The codex command was not found on this computer."
        }));
    } else {
        let caption = if crate::processing::is_local(processing.setting(url)) {
            "API key (optional)"
        } else {
            "API key"
        };
        column = column.child(key_row(root, slot, key_label, caption, window, cx));
    }
    column.into_any_element()
}

fn prompts(root: &SplatRoot, rows: usize, cx: &mut Context<SplatRoot>) -> kit::QuietSection {
    let open = root.pages.settings.recording.prompts_open;
    let mut prompts =
        kit::QuietSection::new("recording-prompts", "Transcript and summary instructions")
            .open(open)
            .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
                root.pages.settings.recording.prompts_open = *open;
                root.pages.settings.reveal = open.then_some(super::Reveal::Instructions);
            }));
    if open {
        for (prompt, label, help) in [
            (
                Prompt::Clean,
                "First pass: clean and mark",
                "Cleans the raw transcript and marks events in it.",
            ),
            (
                Prompt::Review,
                "Second pass: check and summarize",
                "Checks the first pass against the raw transcript, corrects it, and writes the summary. Splat divides its reply at the headings # Review and # Marked transcript.",
            ),
        ] {
            let editor = TextEditor::new(
                match prompt {
                    Prompt::Clean => "clean_prompt",
                    Prompt::Review => "review_prompt",
                },
                root.app.processing.prompt(prompt).to_owned(),
            )
            .name(label)
            .rows(rows)
            .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
                root.app.processing.set_prompt(prompt, words);
            }));
            prompts = prompts.child(
                kit::v_flex()
                    .gap(XS)
                    .w_full()
                    .child(kit::secondary_text(label))
                    .child(editor)
                    .child(kit::help(help)),
            );
            let unchanged = !root.app.processing.prompt_changed(prompt);
            prompts = prompts.child(kit::button::line([Button::quiet(
                match prompt {
                    Prompt::Clean => "reset-clean-prompt",
                    Prompt::Review => "reset-review-prompt",
                },
                "Use Splat’s own instructions",
            )
            .name(format!("Use Splat’s own instructions: {label}"))
            .blocked(unchanged.then_some("These are Splat’s own instructions."))
            .on_click(kit::clicked(cx, move |root| {
                root.app.processing.reset_prompt(prompt);
            }))]));
            prompts = prompts.child(kit::gap(S));
        }
    }
    prompts
}

/// The masked key field shares the form's Save. A replacement is always
/// distinguished from the service's current key.
fn key_row(
    root: &mut SplatRoot,
    slot: KeySlot,
    label: &'static str,
    caption: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let focus = root.app.processing.take_focus_key(slot);
    let key = root.app.processing.key_view(slot);
    let empty = key.typing.trim().is_empty();
    let id = match slot {
        KeySlot::Speech => "speech_api_key",
        KeySlot::Llm => "llm_api_key",
    };
    // A TextField keeps its first placeholder as well as its edit history.
    let placeholder = if key.fits {
        "Paste a new key to replace it"
    } else {
        "Paste the key"
    };
    let input = (
        gpui::ElementId::from((id, key.input.revision())),
        placeholder,
    );
    let field = TextField::new(input, key.typing)
        .placeholder(placeholder)
        .name(label)
        .masked()
        .focus(focus)
        .on_enter(super::act(cx, move |root, _, cx| {
            if root.app.processing.key_can_submit(key.input) {
                save(root);
                cx.notify();
            }
        }))
        .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
            if root.app.processing.edit_key(key.input, words) {
                root.pages.settings.recording.edited_key = Some(slot);
            }
        }));
    let mut block = kit::v_flex()
        .gap(XS)
        .child(kit::secondary_text(caption))
        .child(field);
    let mut status = kit::wrapping_row()
        .gap(S)
        .min_h(crate::gui::theme::Density::Read.control());
    if key.not_kept.is_none() {
        if let Some(words) = key.pending {
            status = status.child(kit::status(&kit::Status::new(
                icons::BUSY,
                words,
                c.connection.busy,
            )));
        } else if !empty && key.fits {
            status = status.child(kit::status(&kit::Status::new(
                icons::WARN,
                "Replacement key not saved.",
                c.result.warning,
            )));
        } else if !empty {
            status = status.child(kit::secondary_text("Save settings to keep this key."));
        } else if key.saved {
            status = status.child(kit::status(&kit::Status::new(
                icons::OK,
                "Saved on this computer.",
                c.document.saved,
            )));
        }
    }
    if let Some(remove) = key.remove {
        // Tab to Remove shows the key's state with its action, clear of the footer.
        let id = gpui::ElementId::Name(format!("{id}-remove").into());
        let handle = kit::focus::own_handle(&id, window, cx);
        let reveal = kit::focus::due(&handle, window, cx);
        let button = Button::quiet(
            id,
            if remove.temporary {
                "Remove temporary key"
            } else {
                "Remove key"
            },
        )
        .track(&handle)
        .fit()
        .name(format!("{}: {label}", remove.label))
        .on_click(kit::clicked(cx, move |root| {
            root.pages.settings.recording.dialog = Some(Dialog::Remove(remove.clone()));
        }));
        status = status
            .child(button)
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)));
    }
    block = block.child(status);
    let mut column = kit::v_flex().gap(XS).pb(L).child(block);
    if let Some(words) = key.for_another {
        column = column.child(Message::new(Tone::Warning, words).small());
    }
    if let Some(words) = key.not_kept {
        let mut message = Message::new(Tone::Error, words).small();
        if let Some(retry) = key.retry {
            message = message.action(
                Button::secondary(format!("{id}-retry"), retry.label())
                    .name(format!("{}: {label}", retry.label()))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.processing.retry_key(&retry);
                    })),
            );
        }
        column = column.child(message);
    }
    // A repair link must reveal the whole key field, including its caption
    // and the line that explains what Save will do.
    let reveal = focus
        || root.pages.settings.recording.edited_key == Some(slot)
        || (key.held || !empty) && std::mem::take(&mut root.pages.settings.recording.reveal_key);
    kit::reveal::revealed(column, reveal.then_some(kit::reveal::Align::Least))
}
