//! Settings → Recording and processing: the recorder
//! and its input, the speech service, the transcript and summary service with their keys, and
//! the two prompts; the tab's notices in its footer.
use crate::credentials::KeySlot;
use crate::gui::kit::{self, Button, Dropdown, Message, Pane, TextEditor, TextField, Tone};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{
    FORM_WIDTH, L, PANEL_MIN_WIDTH, S, SCROLL_BAR_WIDTH, Type, XL, XS, colors,
};
use crate::gui::{SplatRoot, icons};
use crate::processing::settings::view::{KeyRemoval, Press, Prompt, Recorder, Setting};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*};

/// The tab's own GPUI state.
#[derive(Default)]
pub struct State {
    /// `Transcript and summary instructions` is open.
    pub(crate) prompts_open: bool,
    dialog: Option<Dialog>,
}

enum Dialog {
    Remove(KeyRemoval),
    Compare {
        title: String,
        sides: [gpui::SharedString; 2],
    },
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = root.app.processing.footer_lines();
    let state = root.app.processing.settings_state();
    let save = kit::SaveRow::new(crate::SettingsForm::Recording, "Save settings", &state)
        .key(true)
        .on_save(cx.listener(|root, _, _, cx| {
            root.app.processing.save_settings();
            cx.notify();
        }))
        .on_discard(cx.listener(|root, _, _, cx| {
            root.app.processing.discard_settings();
            cx.notify();
        }));
    let privacy = kit::help(
        "You choose when to record. Splat sends nothing until you select Process. Each API key has its own Save key.",
    );
    let header = kit::v_flex()
        .flex_none()
        .pt(L)
        .pl(S)
        .pr(SCROLL_BAR_WIDTH + S)
        .gap(S)
        .child(pair(privacy, save).items_center())
        .child(kit::rule());
    let scope = kit::UndoScope::new("recording-settings");
    let mut pane = Pane::new("recording-settings")
        .flush()
        .scope(&scope)
        .header(header)
        .child(
            // A leading quiet action and the instruction caret hang into the left inset.
            kit::v_flex()
                .px(S)
                .child(input_section(root, cx))
                .child(pair(
                    service_section(root, KeySlot::Speech, window, cx),
                    service_section(root, KeySlot::Llm, window, cx),
                )),
        );
    for line in kit::messages::lines(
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
                        });
            } else {
                root.app.processing.footer_press(press);
            }
            cx.notify();
        }),
    ) {
        pane = pane.footer(line);
    }
    div()
        .size_full()
        .child(pane)
        .children(dialog(root, cx))
        .into_any_element()
}

fn close_dialog(root: &mut SplatRoot) {
    root.pages.settings.recording.dialog = None;
}

fn dialog(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let content = match root.pages.settings.recording.dialog.as_ref()? {
        Dialog::Remove(removal) => remove_dialog(removal.clone(), cx),
        Dialog::Compare {
            title,
            sides: [mine, file],
        } => {
            let side = |id: &'static str, label: &'static str, words: &gpui::SharedString| {
                kit::v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(XS)
                    .child(kit::label(label, 0))
                    .child(
                        TextEditor::new(id, words.clone())
                            .name(label)
                            .read_only(true)
                            .rows(10),
                    )
            };
            kit::Dialog::new("recording-comparison", title.clone())
                .child(
                    kit::flex_row()
                        .w_full()
                        .gap(S)
                        .child(side("recording-draft", "Your draft", mine))
                        .child(side("recording-file", "In the file", file)),
                )
                .action(
                    Button::secondary("close-comparison", "Close")
                        .on_click(kit::clicked(cx, close_dialog)),
                )
        }
    };
    Some(
        content
            .on_escape(super::act(cx, |root, _, cx| {
                close_dialog(root);
                cx.notify();
            }))
            .into_any_element(),
    )
}

fn remove_dialog(removal: KeyRemoval, cx: &mut Context<SplatRoot>) -> kit::Dialog {
    let detail = if removal.temporary {
        "Splat will forget the temporary key. An older saved key may become available again."
    } else {
        "Splat will remove this key from this computer. You will need to paste it again to use it."
    };
    kit::Dialog::new("remove-processing-key", format!("{}?", removal.label))
            .child(kit::body_text(detail))
            .destructive(
                Button::destructive("remove-key-confirm", "Remove key").on_click(kit::clicked(
                    cx,
                    move |root| {
                        if matches!(&root.pages.settings.recording.dialog, Some(Dialog::Remove(pending)) if pending == &removal) {
                            close_dialog(root);
                            root.app.processing.confirm_removal(&removal, &root.ctx);
                        }
                    },
                )),
            )
            .action(
                Button::secondary("remove-key-cancel", "Cancel").on_click(kit::clicked(cx, close_dialog)),
            )
}

/// Share the same column edges above and below the scroll. A side panel can leave room for
/// only one column. Wrapping keeps the same fields and keyboard order in both layouts.
fn pair(left: impl IntoElement, right: impl IntoElement) -> gpui::Div {
    let column = || div().flex_1().min_w(PANEL_MIN_WIDTH).max_w(FORM_WIDTH);
    kit::flex_row()
        .w_full()
        .flex_wrap()
        .gap_x(XL)
        .gap_y(XS)
        .child(column().child(left))
        .child(column().child(right))
}

fn input_section(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let mut column = kit::v_flex().child(kit::group_heading("Recording", 0, false));
    match root.app.processing.recorder() {
        Recorder::Looking => column = column.child(kit::help("Looking for a recorder…")),
        Recorder::None => {}
        Recorder::Found { help, inputs } => {
            if let Some(inputs) = inputs {
                let chosen = root.app.processing.chosen_input().map(str::to_owned);
                let at = inputs.iter().position(|(name, _)| *name == chosen);
                let names: Vec<String> = inputs.iter().map(|(_, words)| words.clone()).collect();
                let values: Vec<Option<String>> =
                    inputs.into_iter().map(|(name, _)| name).collect();
                // `Choose input` on the session's recording asks for the keyboard here, once.
                let focus = std::mem::take(&mut root.app.processing.focus_input);
                let input = Dropdown::new("recording_input", "Recording input", names, at)
                    .focus(focus)
                    .on_select(cx.listener(move |root, index: &usize, _, cx| {
                        if let Some(value) = values.get(*index) {
                            root.app.processing.set_input(value.clone());
                            cx.notify();
                        }
                    }));
                let line = pair(input, kit::help(help)).items_center();
                column = column.child(kit::field("Input", None, None, line).pb_0());
            } else {
                column = column.child(kit::help(help));
            }
        }
    }
    column.into_any_element()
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
        .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
            root.app.processing.set_setting(setting, words);
        }));
    kit::v_flex()
        .gap(XS)
        .pb(L)
        .child(kit::secondary_text(label))
        .child(field)
        .when(blocks, |block| {
            block.child(Message::new(Tone::Warning, reason).small())
        })
        .when_some(help, |block, help| block.child(kit::help(help)))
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
    let (names, current) = processing.services(slot);
    let custom = (slot == KeySlot::Speech && current == names[names.len() - 1])
        .then_some("The custom service must support the OpenAI audio/transcriptions API.");
    let at = names.iter().position(|name| *name == current);
    let choices = names.clone();
    let service = Dropdown::new(id, name, names, at).on_select(cx.listener(
        move |root, index: &usize, _, cx| {
            if let Some(name) = choices.get(*index) {
                root.app.processing.choose_service(slot, name);
                cx.notify();
            }
        },
    ));
    let codex = slot == KeySlot::Llm && processing.uses_codex();
    let mut column = kit::v_flex()
        .child(kit::group_heading(heading, 0, false))
        .child(div().pb(S).child(kit::help(intro)))
        .child(kit::field("Service", custom.map(Into::into), None, service));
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
    if slot == KeySlot::Llm {
        column = column.child(prompts(root, cx));
    }
    column.into_any_element()
}

fn prompts(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> kit::QuietSection {
    let open = root.pages.settings.recording.prompts_open;
    let mut prompts =
        kit::QuietSection::new("recording-prompts", "Transcript and summary instructions")
            .open(open)
            .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
                root.pages.settings.recording.prompts_open = *open;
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
            .rows(6)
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
            if root.app.processing.prompt_changed(prompt) {
                prompts = prompts.child(
                    Button::quiet(
                        match prompt {
                            Prompt::Clean => "reset-clean-prompt",
                            Prompt::Review => "reset-review-prompt",
                        },
                        "Reset",
                    )
                    .name(format!("Reset: {label}"))
                    .line_start()
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.processing.reset_prompt(prompt);
                    })),
                );
            }
            prompts = prompts.child(kit::gap(S));
        }
    }
    prompts
}

/// An API key: its field and `Save key` on one line, the reason or the saved status under it,
/// its faults, and `Remove … key` while one is saved or held.
fn key_row(
    root: &mut SplatRoot,
    slot: KeySlot,
    label: &'static str,
    caption: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let focus = slot == KeySlot::Speech && root.app.processing.take_focus_speech_key();
    let key = root.app.processing.key_view(slot);
    let empty = key.typing.trim().is_empty();
    let show_save = !empty || (!key.saved && !key.held) || !key.fits;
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
    let input = (gpui::ElementId::from((id, key.revision)), placeholder);
    let field = TextField::new(input, key.typing)
        .placeholder(placeholder)
        .name(label)
        .masked()
        .focus(focus)
        .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
            root.app.processing.edit_key(slot, key.revision, words);
        }));
    let mut line = kit::h_flex()
        .gap(S)
        .w_full()
        .child(div().flex_1().min_w_0().child(field));
    if show_save {
        line = line.child(
            Button::secondary(format!("{id}-save"), "Save key")
                .name(format!("Save key: {label}"))
                .blocked(key.blocked)
                .on_click(kit::clicked(cx, move |root| {
                    let SplatRoot { app, ctx, .. } = root;
                    app.processing.save_key(slot, ctx);
                })),
        );
    }
    let mut block = kit::v_flex()
        .gap(XS)
        .child(kit::secondary_text(caption))
        .child(line);
    if key.not_kept.is_none() {
        if let Some(words) = key.pending {
            block = block.child(kit::status(&kit::Status::new(
                icons::BUSY,
                words,
                c.connection.busy,
            )));
        } else if let Some(reason) = key.blocked.filter(|_| show_save) {
            block = block.child(kit::secondary_text(reason));
        } else if !empty && key.saved && key.fits {
            block = block.child(kit::status(&kit::Status::new(
                icons::WARN,
                "Replacement key not saved.",
                c.result.warning,
            )));
        } else if key.saved && key.fits {
            block = block.child(kit::status(&kit::Status::new(
                icons::OK,
                "Saved on this computer.",
                c.document.saved,
            )));
        } else {
            block = block.child(div().h(Type::Small.line_px()));
        }
    }
    let mut column = kit::v_flex().gap(XS).pb(L).child(block);
    if let Some(words) = key.for_another {
        column = column.child(Message::new(Tone::Warning, words).small());
    }
    if let Some(words) = key.not_kept {
        let mut message = Message::new(Tone::Error, words).small();
        if let Some(retry) = key.retry {
            message = message.action(
                Button::secondary(format!("{id}-retry"), retry)
                    .name(format!("{retry}: {label}"))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.processing.retry_key(slot, &root.ctx);
                    })),
            );
        }
        column = column.child(message);
    }
    if let Some(remove) = key.remove {
        // Tab to Remove shows the key's state with its action, clear of the footer.
        let id = gpui::ElementId::Name(format!("{id}-remove").into());
        let handle = kit::focus::own_handle(&id, window, cx);
        let reveal = kit::focus::due(&handle, window, cx);
        let button = Button::quiet(id, remove.label.clone())
            .track(&handle)
            .line_start()
            .fit()
            .name(format!("{}: {label}", remove.label))
            .on_click(kit::clicked(cx, move |root| {
                root.pages.settings.recording.dialog = Some(Dialog::Remove(remove.clone()));
            }));
        column = column
            .child(button)
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)));
    }
    column.into_any_element()
}
