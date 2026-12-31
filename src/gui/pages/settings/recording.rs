use crate::credentials::KeySlot;
use crate::gui::kit::{self, Button, Dropdown, Message, Pane, TextEditor, TextField, Tone};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{FORM_WIDTH, L, S, SCROLL_BAR_WIDTH, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::processing::settings::{
    KeyRow, Press, ProcessingSettings, Prompt, Question, ServiceChoice, ServiceEdit, ServiceFocus,
    Setting,
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use std::{cell::RefCell, rc::Rc};
#[derive(Default)]
pub struct State {
    /// None: open where the instructions have their own column.
    pub(crate) prompts_open: Option<bool>,
    services_open: bool,
    /// The services whose address and model the DM opened or closed.
    other_open: [Option<bool>; 2],
    visible_warnings: Rc<RefCell<Vec<Setting>>>,
    reveal_key: bool,
    edited_key: Option<KeySlot>,
    pub(super) shown: bool,
    comparison: Option<[SharedString; 2]>,
}

impl State {
    pub(crate) fn resume_key(&mut self) {
        self.services_open = true;
        self.reveal_key = true;
    }
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if !root.pages.settings.recording.shown {
        root.app.processing.look_again();
        kit::refresh_next_frame(window);
    }
    let state = root.app.processing.save_state();
    let id = crate::SettingsForm::Recording.id();
    let save = kit::SaveBar::new(id, "Save settings", &state)
        .key(root.pages.save.on_page())
        .on_save(kit::clicked(cx, save))
        .on_discard(kit::clicked(cx, |root| {
            if root.app.processing.pasted_keys() {
                root.app.processing.question = Some(Question::Discard)
            } else {
                root.app.processing.discard_settings();
            }
        }));
    let hint = kit::help(
        "Splat sends nothing until you choose Process. Save settings includes any keys you paste.",
    );
    let bar = kit::v_flex()
        .max_w(kit::FormLayout::header_width())
        .child(save);
    let header = kit::v_flex()
        .flex_none()
        .pt(XS)
        .pr(SCROLL_BAR_WIDTH)
        .gap(XS)
        .child(bar)
        .child(hint)
        .child(kit::rule());
    let layout = kit::FormLayout::new(root.page_width(window, cx));
    let rows = (f32::from(window.viewport_size().height) / f32::from(Type::Body.line_px()) / 4.)
        .floor() as usize;
    let services = kit::v_flex()
        .child(input_section(root, cx))
        .child(kit::FormLayout::pair(
            service_section(root, KeySlot::Speech, cx),
            service_section(root, KeySlot::Llm, cx),
        ));
    let instructions = prompts(root, rows.max(6), layout.beside_pairs(), cx);
    let instructions = super::revealed(
        root,
        super::Reveal::Instructions,
        instructions.into_any_element(),
    );
    let keys = saved_services(root, window, cx);
    let keys = super::revealed(root, super::Reveal::SavedKeys, keys.into_any_element());
    // Beside the instructions the keys stay under the services.
    let (services, keys) = match layout.beside_pairs() {
        true => (services.child(keys), None),
        false => (services, Some(keys)),
    };
    let form = layout.with_instructions(services, instructions);
    let pane = Pane::new("recording-settings")
        .header(header)
        .child(kit::v_flex().pr(S).child(form).children(keys));
    root.pages.settings.recording.reveal_key = false;
    root.pages.settings.recording.edited_key = None;
    root.pages.settings.recording.shown = true;
    let mut footer = kit::acts(
        "recording-acts",
        root.app.processing.acts.newest_first(),
        cx,
        |root| &mut root.app.processing,
        |processing: &mut ProcessingSettings| &mut processing.acts,
    );
    let warnings = root.pages.settings.recording.visible_warnings.clone();
    let previous = warnings.take();
    for (tone, words, choices) in root.app.processing.notes(&previous) {
        let mut message = Message::new(tone, words);
        for &(label, press) in choices {
            let button = if matches!(press, Press::Replace | Press::UseFile) {
                Button::destructive(label, label)
            } else {
                Button::secondary(label, label)
            };
            message = message.action(button.on_click(kit::clicked(cx, move |root| {
                file_choice(root, press);
            })));
        }
        footer.push(message.into_any_element());
    }
    div()
        .size_full()
        .child(pane.messages(footer))
        .child(kit::on_prepaint(move |_, window, _| {
            if *warnings.borrow() != previous {
                kit::refresh_next_frame(window);
            }
        }))
        .children(dialog(root, window, cx))
        .into_any_element()
}

fn file_choice(root: &mut SplatRoot, press: Press) {
    let processing = &mut root.app.processing;
    if press == Press::Compare {
        let sides = processing.comparison();
        root.pages.settings.recording.comparison = sides.map(|sides| sides.map(Into::into));
    } else {
        root.pages.settings.recording.comparison = None;
        processing.file_choice(press);
    }
}

fn close_dialog(root: &mut SplatRoot) {
    root.pages.settings.recording.comparison = None;
    root.app.processing.question = None;
}

fn comparison(
    [mine, file]: &[SharedString; 2],
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    use crate::gui::theme::{DIALOG_INSET, READER_MEASURE};
    let height = (window.viewport_size().height - DIALOG_INSET * 2.) * 0.65;
    let sides = kit::DraftComparison::new("recording-diff", mine.clone(), file.clone());
    let choice = |press| kit::clicked(cx, move |root| file_choice(root, press));
    let close = Button::secondary("close-comparison", "Close");
    let keep = Button::secondary("comparison-keep", "Keep mine");
    let take = Button::destructive("comparison-use", "Use the file’s words");
    kit::Dialog::new("recording-comparison", "Recording settings")
        .wide((READER_MEASURE + L + S + SCROLL_BAR_WIDTH) * 2.0)
        .child(kit::target(
            div().h(height).w_full().child(sides),
            "Recording comparison",
        ))
        .action(close.on_click(kit::clicked(cx, close_dialog)))
        .action(keep.on_click(choice(Press::KeepMine)))
        .action(take.on_click(choice(Press::UseFile)))
}

fn dialog(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    if let Some(shown) = &root.pages.settings.recording.comparison {
        let frame = comparison(shown, window, cx).on_escape(kit::on_act(cx, close_dialog));
        return Some(frame.present(window, cx));
    }
    let (title, detail, keep, action) = match root.app.processing.question.as_ref()? {
        Question::Discard => (
            "Discard these changes?".to_owned(),
            "You will need to paste the keys again. Saved keys stay on this computer.".to_owned(),
            "Keep the changes",
            "Discard changes",
        ),
        Question::Remove(key) => {
            let help = if key.temporary {
                "Splat will forget the temporary key. An older saved key may become available again."
            } else {
                "Splat will remove this key from this computer. You will need to paste it again to use it."
            };
            (
                format!("{}?", key.remove),
                format!("{}\n{help}", key.detail),
                "Keep the key",
                "Remove key",
            )
        }
        Question::Replace { keys, .. } => {
            let (title, keep) = if keys.len() == 1 {
                ("Replace this key?", "Keep the key")
            } else {
                ("Replace these keys?", "Keep the saved keys")
            };
            let mut detail = String::from("You cannot undo a replacement.");
            for key in keys {
                detail.push_str(&format!("\n{} · {}", key.name, key.detail));
            }
            (title.to_owned(), detail, keep, "Replace and save")
        }
        Question::ChangeService(slot, _) => (
            format!("Discard the pasted {} key?", match slot {
                KeySlot::Speech => "speech",
                KeySlot::Llm => "transcript and summary",
            }),
            "Changing the service or address clears this key. You will need to paste it again. Saved keys stay on this computer.".to_owned(),
            "Keep the key",
            "Discard key and change",
        ),
    };
    let accept = Button::destructive("recording-question-confirm", action);
    let refuse = Button::secondary("recording-question-keep", keep);
    let frame = kit::Dialog::new("recording-question", title)
        .child(kit::body_text(detail))
        .action(refuse.on_click(kit::clicked(cx, close_dialog)))
        .action(accept.on_click(kit::clicked(cx, |root| root.app.processing.agree())))
        .on_escape(kit::on_act(cx, close_dialog));
    Some(frame.present(window, cx))
}

pub(super) fn save(root: &mut SplatRoot) {
    if root.pages.settings.recording.comparison.is_none() {
        root.app.processing.save_settings();
    }
}

fn saved_services(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> kit::Section {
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
        match root.app.processing.listing(slot) {
            None => continue,
            Some(Ok(words)) => {
                section = section.child(kit::secondary_text(format!("{name} · {words}")));
            }
            Some(Err(error)) => {
                section = section.child(
                    Message::new(Tone::Error, format!("{name} · {error}"))
                        .small()
                        .action(
                            Button::secondary(retry, "Try again")
                                .name(format!("Try again for {name} saved keys"))
                                .on_click(kit::clicked(cx, move |r| {
                                    r.app.processing.check_keys(slot);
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
            .child(kit::body_text(row.name.clone()))
            .child(kit::secondary_text(row.detail.clone()));
        if let Some(error) = &row.error {
            detail = detail.child(Message::new(Tone::Error, error.clone()).small());
        }
        if let Some(words) = row.pending {
            detail = detail.child(kit::secondary_text(words));
        }
        let mut actions = Vec::new();
        if row.temporary {
            let again = row.clone();
            actions.push(
                Button::secondary(format!("saved-service-retry-{at}"), "Try again")
                    .name(format!("Try again: {}", row.name))
                    .blocked(row.pending)
                    .on_click(kit::clicked(cx, move |r| {
                        r.app.processing.save_again(&again);
                    })),
            );
        }
        let reveal = row.temporary && std::mem::take(&mut root.pages.settings.recording.reveal_key);
        if reveal {
            let retry = format!("saved-service-retry-{at}");
            kit::pane_step::request(SharedString::from(retry).into(), window, cx);
        }
        actions.push(remove_button(
            format!("saved-service-remove-{at}"),
            "Saved keys",
            row,
            cx,
        ));
        section = section.child(kit::reveal::revealed(
            kit::FormLayout::pair(detail, kit::button::line(actions))
                .items_center()
                .py(S),
            reveal.then_some(kit::reveal::Align::Least),
        ));
    }
    section
}

fn remove_button(id: String, label: &str, row: KeyRow, cx: &Context<SplatRoot>) -> Button {
    let text = if row.temporary {
        "Remove temporary key"
    } else {
        "Remove key"
    };
    Button::quiet(id, text)
        .name(format!("{}: {label}", row.remove))
        .blocked(row.pending)
        .on_click(kit::clicked(cx, move |r| {
            r.app.processing.question = Some(Question::Remove(row.clone()))
        }))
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
        .on_click(kit::clicked(cx, |root| root.app.processing.look_again()));
    let processing = &root.app.processing;
    let words = if processing.recording_now {
        processing.sound_lock()
    } else {
        processing.sound_status()
    };
    let check = root.app.processing.tool().map(|_| {
        Button::quiet("recording-check", "Check input")
            .hint("Listen for two seconds on this computer. No audio is saved or sent.")
            .blocked(root.app.processing.sound_lock())
            .on_click(kit::clicked(cx, |r| r.app.processing.check_sound(&r.ctx)))
    });
    let mut column = kit::v_flex().child(
        kit::wrapping_row()
            .pt(L)
            .gap(S)
            .child(kit::text::group_label("Recording", 0))
            .child(refresh)
            .children(check)
            .children(words.map(kit::secondary_text)),
    );
    let (help, inputs) = root.app.processing.recorder();
    column = if let Some(inputs) = inputs {
        let chosen = root.app.processing.chosen_input().map(str::to_owned);
        let focus = root.app.processing.take_focus_input();
        let input = Dropdown::keyed("recording_input", "Recording input", inputs, Some(chosen))
            .focus(focus)
            .on_select(kit::on_edit(cx, |root, value: &Option<String>| {
                root.app.processing.set_input(value.clone());
            }));
        column.child(
            kit::field("Input", Some(help.into()), None, input)
                .max_w(FORM_WIDTH)
                .pb_0(),
        )
    } else {
        column.child(kit::help(help))
    };
    column.into_any_element()
}

fn setting_field(
    root: &SplatRoot,
    setting: Setting,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (name, address) = match setting {
        Setting::SpeechUrl => ("Speech address", true),
        Setting::LlmUrl => ("Transcript and summary address", true),
        Setting::SpeechModel => ("Speech model", false),
        Setting::LlmModel => ("Transcript and summary model", false),
    };
    let (label, reason) = match address {
        true => ("Address", "Enter the address."),
        false => ("Model", "Enter the model’s name."),
    };
    let help = (!address).then(|| {
        if setting == Setting::SpeechModel
            && root.app.processing.setting(Setting::SpeechUrl) == crate::processing::OPENAI_URL
        {
            "The name your service gives it. For OpenAI, gpt-transcribe."
        } else {
            "The name your service gives it."
        }
    });
    let value = root.app.processing.setting(setting).to_owned();
    let blocks = root.app.processing.setting_is_blank(setting);
    let field = TextField::new(name, value)
        .name(name)
        .focus(focus)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let change = ServiceEdit::Text(setting, words.to_owned());
            root.app.processing.edit_service(change);
        }));
    let field = field.field(label, blocks.then(|| reason.into()), help.map(Into::into));
    let field = if blocks {
        let warnings = root.pages.settings.recording.visible_warnings.clone();
        field.child(kit::on_prepaint(move |bounds, window, _| {
            if kit::fully_visible(bounds, window) {
                warnings.borrow_mut().push(setting);
            }
        }))
    } else {
        field
    };
    kit::reveal::revealed(field, focus.then_some(kit::reveal::Align::Least))
}

fn service_section(root: &mut SplatRoot, slot: KeySlot, cx: &mut Context<SplatRoot>) -> AnyElement {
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
    let target = root.app.processing.take_service_focus(slot, [url, model]);
    let focus_service = match target {
        Some(ServiceFocus::Choice) => true,
        Some(ServiceFocus::Mismatch(_)) => !root.pages.settings.recording.shown,
        _ => false,
    };
    let section =
        |column| kit::reveal::revealed(column, focus_service.then_some(kit::reveal::Align::Least));
    let processing = &root.app.processing;
    let current = processing.selected_service(slot);
    let custom = (slot == KeySlot::Speech && current.custom())
        .then_some("The custom service must support the OpenAI audio/transcriptions API.");
    let service = Dropdown::keyed(id, name, ServiceChoice::menu(slot), Some(current))
        .focus(focus_service)
        .on_select(kit::on_edit(cx, move |root, choice: &ServiceChoice| {
            root.pages.settings.recording.other_open[slot as usize] = None;
            root.app
                .processing
                .edit_service(ServiceEdit::Service(*choice));
        }));
    let codex = slot == KeySlot::Llm && processing.uses_codex();
    let mut column = kit::v_flex()
        .child(kit::group_heading(heading, 0, false))
        .child(div().pb(S).child(kit::help(intro)))
        .child(kit::field("Service", custom.map(Into::into), None, service));
    if let Some(ServiceFocus::Mismatch(words)) = target {
        let edit = Button::secondary(format!("{id}-keep-draft"), "Edit draft service")
            .on_click(kit::clicked(cx, |root| root.app.processing.clear_focus()));
        return section(column.child(Message::new(Tone::Warning, words).action(edit)));
    }
    let blank = |setting| root.app.processing.setting_is_blank(setting);
    let asks = current.custom() || blank(model) || !codex && blank(url);
    // An empty field stays while the DM fills it.
    let shown = &mut root.pages.settings.recording.other_open[slot as usize];
    let focus = match target {
        Some(ServiceFocus::Field(field)) => Some(field),
        _ => None,
    };
    if focus.is_some() {
        *shown = Some(true);
    }
    let open = asks && *shown.get_or_insert(true) || *shown == Some(true);
    let other = {
        let value = |setting| root.app.processing.setting(setting).trim();
        let host = value(url).split("://").last().unwrap_or_default();
        let host = host.split('/').next().unwrap_or_default();
        let (heading, host) = if codex {
            ("Model", "")
        } else {
            ("Address and model", host)
        };
        let parts = [heading, host, value(model)];
        let title = if open {
            heading.to_owned()
        } else {
            crate::design::joined(parts)
        };
        kit::QuietSection::new(format!("{id}-other"), title)
            .open(open)
            .on_toggle(kit::on_edit(cx, move |root, open: &bool| {
                root.pages.settings.recording.other_open[slot as usize] = Some(*open);
            }))
    };
    let mut fields = Vec::new();
    if open && !codex {
        fields.push(setting_field(root, url, focus == Some(url), cx));
    }
    if open {
        fields.push(setting_field(root, model, focus == Some(model), cx));
    }
    let other = other.children(fields);
    if codex {
        column = column.child(other);
        column = column.child(kit::help(if root.app.processing.codex_found() {
            "Uses your Codex sign-in. It cannot change your campaign files. No API key is needed here. Codex cannot take audio; the speech service turns it into text first."
        } else {
            "The codex command was not found on this computer."
        }));
    } else {
        let caption = if crate::processing::is_local(processing.setting(url)) {
            "API key (optional)"
        } else {
            API_KEY
        };
        // The key is what the DM must give. The rest has a value already.
        let focus_key = matches!(target, Some(ServiceFocus::Key));
        let key = key_row(root, slot, key_label, caption, focus_key, cx);
        column = match current.custom() {
            true => column.child(other).child(key),
            false => column.child(key).child(other),
        };
    }
    section(column)
}

fn prompts(
    root: &SplatRoot,
    rows: usize,
    beside: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::Section {
    let open = root.pages.settings.recording.prompts_open.unwrap_or(beside);
    let mut prompts =
        kit::QuietSection::new("recording-prompts", "Transcript and summary instructions")
            .open(open)
            .on_toggle(kit::on_edit(cx, |root, open: &bool| {
                root.pages.settings.recording.prompts_open = Some(*open);
                root.pages.settings.reveal = open.then_some(super::Reveal::Instructions);
            }));
    if open {
        for (prompt, id, reset, label, help) in [
            (
                Prompt::Clean,
                "clean_prompt",
                "reset-clean-prompt",
                "First pass: clean and mark",
                "Cleans the raw transcript and marks events in it.",
            ),
            (
                Prompt::Review,
                "review_prompt",
                "reset-review-prompt",
                "Second pass: check and summarize",
                "Checks the first pass against the raw transcript, corrects it, and writes the summary. Splat divides its reply at the headings # Review and # Marked transcript.",
            ),
        ] {
            let processing = &root.app.processing;
            let editor = TextEditor::new(id, processing.prompt(prompt).to_owned())
                .name(label)
                .rows(rows)
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    // A narrower page does not close the section over the DM's words.
                    root.pages.settings.recording.prompts_open = Some(true);
                    root.app.processing.set_prompt(prompt, words);
                }));
            let own = "Use Splat’s own instructions";
            let unchanged = !processing.prompt_changed(prompt);
            let reset = Button::quiet(reset, own)
                .name(format!("{own}: {label}"))
                .blocked(unchanged.then_some("These are Splat’s own instructions."))
                .on_click(kit::clicked(cx, move |r| {
                    r.app.processing.reset_prompt(prompt)
                }));
            prompts = prompts
                .child(
                    kit::v_flex()
                        .gap(XS)
                        .w_full()
                        .child(kit::secondary_text(label))
                        .child(editor)
                        .child(kit::help(help)),
                )
                .child(kit::button::flush_line([reset]))
                .child(kit::gap(S));
        }
    }
    prompts
}

const API_KEY: &str = "API key";

fn key_row(
    root: &mut SplatRoot,
    slot: KeySlot,
    label: &'static str,
    caption: &'static str,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let key = root.app.processing.key_view(slot);
    let empty = key.typing.trim().is_empty();
    let held = key.remove.as_ref().is_some_and(|row| row.temporary);
    let resumed = (held || !empty) && std::mem::take(&mut root.pages.settings.recording.reveal_key);
    let focus = focus || resumed;
    let id = match slot {
        KeySlot::Speech => "speech_api_key",
        KeySlot::Llm => "llm_api_key",
    };
    let placeholder = if key.fits {
        "Paste a new key to replace it"
    } else {
        "Paste the key"
    };
    let input = gpui::ElementId::from((id, key.revision));
    let field = TextField::new(input, key.typing)
        .placeholder(placeholder)
        .name(label)
        .masked(label)
        .focus(focus)
        .on_enter(kit::on_window_act(cx, move |root, _, cx| {
            if root.app.processing.pasted_key(slot) {
                save(root);
                cx.notify();
            }
        }))
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            if root.app.processing.edit_key(slot, key.revision, words) {
                root.pages.settings.recording.edited_key = Some(slot);
            }
        }));
    let mut block = kit::v_flex()
        .gap(XS)
        .child(kit::secondary_text(caption))
        .child(field);
    let status = match key.pending {
        _ if key.fault.is_some() => None,
        Some(words) => Some((icons::BUSY, words, c.connection.busy)),
        None if !empty && key.fits => {
            Some((icons::WARN, "Replacement key not saved.", c.result.warning))
        }
        None if !empty => Some((icons::WARN, "Key not saved.", c.result.warning)),
        None => (key.saved).then_some((icons::OK, "Saved on this computer.", c.document.saved)),
    };
    let status = status.map(|(icon, words, color)| kit::Status::new(icon, words, color));
    let mut status = kit::wrapping_row()
        .gap(S)
        .min_h(crate::gui::theme::Density::Read.control())
        .children(status.map(|status| kit::status(&status)));
    if key.needed && caption == API_KEY {
        let needed = "Needed before you can process a recording.";
        status = status.child(kit::secondary_text(needed));
    }
    if let Some(remove) = key.remove {
        status = status.child(remove_button(format!("{id}-remove"), label, remove, cx).fit());
    }
    block = block.child(status);
    let mut column = kit::v_flex().gap(XS).pb(L).child(block);
    if let Some(words) = key.for_another {
        column = column.child(Message::new(Tone::Warning, words).small());
    }
    if let Some(words) = key.fault {
        let mut message = Message::new(Tone::Error, words).small();
        if key.retry {
            message = message.action(
                Button::secondary(format!("{id}-retry"), "Try again")
                    .name(format!("Try again: {label}"))
                    .on_click(kit::clicked(cx, move |r| r.app.processing.retry_key(slot))),
            );
        }
        column = column.child(message);
    }
    let reveal = focus || root.pages.settings.recording.edited_key == Some(slot);
    kit::reveal::revealed(column, reveal.then_some(kit::reveal::Align::Least))
}
