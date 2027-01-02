use crate::credentials::KeySlot;
use crate::gui::icons;
use crate::gui::kit::{self, Button, Dropdown, Message, Pane, TextEditor, TextField, Tone};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{FORM_WIDTH, L, S, SCROLL_BAR_WIDTH, Type, XS, colors};
use crate::processing::settings::{
    KeyRow, Press, Prompt, Question, ServiceChoice, ServiceEdit, ServiceFocus, Setting,
};
use crate::{Host, Page, Reveal, revealed};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div,
};
use std::{cell::RefCell, rc::Rc};
#[derive(Default)]
pub struct State {
    /// None: open where the instructions have their own column.
    prompts_open: Option<bool>,
    services_open: bool,
    /// The services whose address and model the DM opened or closed.
    other_open: [Option<bool>; 2],
    visible_warnings: Rc<RefCell<Vec<Setting>>>,
    reveal_key: bool,
    edited_key: Option<KeySlot>,
    shown: bool,
    comparison: Option<[SharedString; 2]>,
}

impl State {
    pub fn resume_key(&mut self) {
        self.services_open = true;
        self.reveal_key = true;
    }

    pub fn hide(&mut self) {
        self.shown = false;
    }
}

/// The desktop owns what has Undo and Ctrl+S: the save bar and the results.
pub struct Shell {
    pub save: AnyElement,
    pub results: Vec<AnyElement>,
    pub width: Pixels,
}

pub fn render(
    page: &mut Page,
    host: &Host,
    shell: Shell,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !page.recording.shown {
        page.processing.look_again();
        kit::refresh_next_frame(window);
    }
    let hint = kit::help(
        "Splat sends nothing until you choose Process. Save settings includes any keys you paste.",
    );
    let bar = kit::v_flex()
        .max_w(kit::FormLayout::header_width())
        .child(shell.save);
    let header = kit::v_flex()
        .flex_none()
        .pt(XS)
        .pr(SCROLL_BAR_WIDTH)
        .gap(XS)
        .child(bar)
        .child(hint)
        .child(kit::rule());
    let layout = kit::FormLayout::new(shell.width);
    let rows = (f32::from(window.viewport_size().height) / f32::from(Type::Body.line_px()) / 4.)
        .floor() as usize;
    let services = kit::v_flex()
        .child(input_section(page, host))
        .child(kit::FormLayout::pair(
            service_section(page, host, KeySlot::Speech),
            service_section(page, host, KeySlot::Llm),
        ));
    let instructions = prompts(page, host, rows.max(6), layout.beside_pairs());
    let instructions = revealed(page.reveal, Reveal::Instructions, instructions);
    let keys = saved_services(page, host, window, cx);
    let keys = revealed(page.reveal, Reveal::SavedKeys, keys);
    // Beside the instructions the keys stay under the services.
    let (services, keys) = match layout.beside_pairs() {
        true => (services.child(keys), None),
        false => (services, Some(keys)),
    };
    let form = layout.with_instructions(services, instructions);
    let pane = Pane::new("recording-settings")
        .header(header)
        .child(kit::v_flex().pr(S).child(form).children(keys));
    page.recording.reveal_key = false;
    page.recording.edited_key = None;
    page.recording.shown = true;
    let mut footer = shell.results;
    let warnings = page.recording.visible_warnings.clone();
    let previous = warnings.take();
    for (tone, words, choices) in page.processing.notes(&previous) {
        let mut message = Message::new(tone, words);
        for &(label, press) in choices {
            let button = if matches!(press, Press::Replace | Press::UseFile) {
                Button::destructive(label, label)
            } else {
                Button::secondary(label, label)
            };
            message = message.action(button.on_click(host.clicked(move |page| {
                file_choice(page, press);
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
        .children(dialog(page, host, window, cx))
        .into_any_element()
}

fn file_choice(page: &mut Page, press: Press) {
    let processing = &mut page.processing;
    if press == Press::Compare {
        let sides = processing.comparison();
        page.recording.comparison = sides.map(|sides| sides.map(Into::into));
    } else {
        page.recording.comparison = None;
        processing.file_choice(press);
    }
}

fn close_dialog(page: &mut Page) {
    page.recording.comparison = None;
    page.processing.question = None;
}

fn comparison([mine, file]: &[SharedString; 2], host: &Host, window: &Window) -> kit::Dialog {
    use crate::gui::theme::{DIALOG_INSET, READER_MEASURE};
    let height = (window.viewport_size().height - DIALOG_INSET * 2.) * 0.65;
    let sides = kit::DraftComparison::new("recording-diff", mine.clone(), file.clone()).plain();
    let choice = |press| host.clicked(move |page| file_choice(page, press));
    let close = Button::secondary("close-comparison", "Close");
    let keep = Button::secondary("comparison-keep", "Keep mine");
    let take = Button::destructive("comparison-use", "Use the file’s words");
    kit::Dialog::new("recording-comparison", "Recording settings")
        .wide((READER_MEASURE + L + S + SCROLL_BAR_WIDTH) * 2.0)
        .child(kit::target(
            div().h(height).w_full().child(sides),
            "Recording comparison",
        ))
        .action(close.on_click(host.clicked(close_dialog)))
        .action(keep.on_click(choice(Press::KeepMine)))
        .action(take.on_click(choice(Press::UseFile)))
}

fn dialog(page: &Page, host: &Host, window: &Window, cx: &mut App) -> Option<AnyElement> {
    if let Some(shown) = &page.recording.comparison {
        let frame = comparison(shown, host, window).on_escape(host.on_act(close_dialog));
        return Some(frame.present(window, cx));
    }
    let (title, detail, keep, action) = match page.processing.question.as_ref()? {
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
        .action(refuse.on_click(host.clicked(close_dialog)))
        .action(accept.on_click(host.clicked(|page| page.processing.agree())))
        .on_escape(host.on_act(close_dialog));
    Some(frame.present(window, cx))
}

pub fn discard(page: &mut Page) {
    if page.processing.pasted_keys() {
        page.processing.question = Some(Question::Discard)
    } else {
        page.processing.discard_settings();
    }
}

pub fn save(page: &mut Page) {
    if page.recording.comparison.is_none() {
        page.processing.save_settings();
    }
}

fn saved_services(page: &mut Page, host: &Host, window: &Window, cx: &mut App) -> kit::Section {
    let open = page.recording.services_open;
    let mut section = kit::QuietSection::new("saved-services", "Saved keys")
        .open(open)
        .on_toggle(host.on_edit(|page, open: &bool| {
            page.recording.services_open = *open;
            *page.reveal = open.then_some(Reveal::SavedKeys);
        }));
    if !open {
        return section;
    }
    let mut complete = true;
    for (slot, name, retry) in [
        (KeySlot::Speech, "Speech", "check-saved-speech"),
        (KeySlot::Llm, "Transcript and summary", "check-saved-text"),
    ] {
        match page.processing.listing(slot) {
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
                                .on_click(host.clicked(move |page| {
                                    page.processing.check_keys(slot);
                                })),
                        ),
                );
            }
        }
        complete = false;
    }
    let rows = page.processing.other_keys();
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
                    .on_click(host.clicked(move |page| {
                        page.processing.save_again(&again);
                    })),
            );
        }
        let reveal = row.temporary && std::mem::take(&mut page.recording.reveal_key);
        if reveal {
            let retry = format!("saved-service-retry-{at}");
            kit::pane_step::request(SharedString::from(retry).into(), window, cx);
        }
        actions.push(remove_button(
            format!("saved-service-remove-{at}"),
            "Saved keys",
            row,
            host,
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

fn remove_button(id: String, label: &str, row: KeyRow, host: &Host) -> Button {
    let text = if row.temporary {
        "Remove temporary key"
    } else {
        "Remove key"
    };
    Button::quiet(id, text)
        .name(format!("{}: {label}", row.remove))
        .blocked(row.pending)
        .on_click(
            host.clicked(move |page| {
                page.processing.question = Some(Question::Remove(row.clone()))
            }),
        )
}

fn input_section(page: &mut Page, host: &Host) -> AnyElement {
    let refresh = Button::quiet("recording-refresh", "Refresh")
        .hint("Look for recording devices again")
        .blocked(
            page.processing
                .probing()
                .then_some("Looking for recording devices."),
        )
        .on_click(host.clicked(|page| page.processing.look_again()));
    let processing = &page.processing;
    let words = if processing.recording_now {
        processing.sound_lock()
    } else {
        processing.sound_status()
    };
    let check = page.processing.tool().map(|_| {
        Button::quiet("recording-check", "Check input")
            .hint("Listen for two seconds on this computer. No audio is saved or sent.")
            .blocked(page.processing.sound_lock())
            .on_click(host.clicked(|page| page.processing.check_sound(page.ctx)))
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
    let (help, inputs) = page.processing.recorder();
    column = if let Some(inputs) = inputs {
        let chosen = page.processing.chosen_input().map(str::to_owned);
        let focus = page.processing.take_focus_input();
        let input = Dropdown::keyed("recording_input", "Recording input", inputs, Some(chosen))
            .focus(focus)
            .on_select(host.on_edit(|page, value: &Option<String>| {
                page.processing.set_input(value.clone());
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

fn setting_field(page: &Page, host: &Host, setting: Setting, focus: bool) -> AnyElement {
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
            && page.processing.setting(Setting::SpeechUrl) == crate::processing::OPENAI_URL
        {
            "The name your service gives it. For OpenAI, gpt-transcribe."
        } else {
            "The name your service gives it."
        }
    });
    let value = page.processing.setting(setting).to_owned();
    let blocks = page.processing.setting_is_blank(setting);
    let field = TextField::new(name, value)
        .name(name)
        .focus(focus)
        .on_change(host.on_edit(move |page, words: &str| {
            let change = ServiceEdit::Text(setting, words.to_owned());
            page.processing.edit_service(change);
        }));
    let field = field.field(label, blocks.then(|| reason.into()), help.map(Into::into));
    let field = if blocks {
        let warnings = page.recording.visible_warnings.clone();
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

fn service_section(page: &mut Page, host: &Host, slot: KeySlot) -> AnyElement {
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
    let target = page.processing.take_service_focus(slot, [url, model]);
    let focus_service = match target {
        Some(ServiceFocus::Choice) => true,
        Some(ServiceFocus::Mismatch(_)) => !page.recording.shown,
        _ => false,
    };
    let section =
        |column| kit::reveal::revealed(column, focus_service.then_some(kit::reveal::Align::Least));
    let processing = &page.processing;
    let current = processing.selected_service(slot);
    let custom = (slot == KeySlot::Speech && current.custom())
        .then_some("The custom service must support the OpenAI audio/transcriptions API.");
    let service = Dropdown::keyed(id, name, ServiceChoice::menu(slot), Some(current))
        .focus(focus_service)
        .on_select(host.on_edit(move |page, choice: &ServiceChoice| {
            page.recording.other_open[slot as usize] = None;
            page.processing.edit_service(ServiceEdit::Service(*choice));
        }));
    let codex = slot == KeySlot::Llm && processing.uses_codex();
    let mut column = kit::v_flex()
        .child(kit::group_heading(heading, 0, false))
        .child(div().pb(S).child(kit::help(intro)))
        .child(kit::field("Service", custom.map(Into::into), None, service));
    if let Some(ServiceFocus::Mismatch(words)) = target {
        let edit = Button::secondary(format!("{id}-keep-draft"), "Edit draft service")
            .on_click(host.clicked(|page| page.processing.clear_focus()));
        return section(column.child(Message::new(Tone::Warning, words).action(edit)));
    }
    let blank = |setting| page.processing.setting_is_blank(setting);
    let asks = current.custom() || blank(model) || !codex && blank(url);
    // An empty field stays while the DM fills it.
    let shown = &mut page.recording.other_open[slot as usize];
    let focus = match target {
        Some(ServiceFocus::Field(field)) => Some(field),
        _ => None,
    };
    if focus.is_some() {
        *shown = Some(true);
    }
    let open = asks && *shown.get_or_insert(true) || *shown == Some(true);
    let other = {
        let value = |setting| page.processing.setting(setting).trim();
        let site = value(url).split("://").last().unwrap_or_default();
        let site = site.split('/').next().unwrap_or_default();
        let (heading, site) = if codex {
            ("Model", "")
        } else {
            ("Address and model", site)
        };
        let parts = [heading, site, value(model)];
        let title = if open {
            heading.to_owned()
        } else {
            crate::design::joined(parts)
        };
        kit::QuietSection::new(format!("{id}-other"), title)
            .open(open)
            .on_toggle(host.on_edit(move |page, open: &bool| {
                page.recording.other_open[slot as usize] = Some(*open);
            }))
    };
    let mut fields = Vec::new();
    if open && !codex {
        fields.push(setting_field(page, host, url, focus == Some(url)));
    }
    if open {
        fields.push(setting_field(page, host, model, focus == Some(model)));
    }
    let other = other.children(fields);
    if codex {
        column = column.child(other);
        column = column.child(kit::help(if page.processing.codex_found() {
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
        let key = key_row(page, host, slot, key_label, caption, focus_key);
        column = match current.custom() {
            true => column.child(other).child(key),
            false => column.child(key).child(other),
        };
    }
    section(column)
}

fn prompts(page: &Page, host: &Host, rows: usize, beside: bool) -> kit::Section {
    let open = page.recording.prompts_open.unwrap_or(beside);
    let mut prompts =
        kit::QuietSection::new("recording-prompts", "Transcript and summary instructions")
            .open(open)
            .on_toggle(host.on_edit(|page, open: &bool| {
                page.recording.prompts_open = Some(*open);
                *page.reveal = open.then_some(Reveal::Instructions);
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
            let processing = &page.processing;
            let editor = TextEditor::new(id, processing.prompt(prompt).to_owned())
                .name(label)
                .rows(rows)
                .on_change(host.on_edit(move |page, words: &str| {
                    // A narrower page does not close the section over the DM's words.
                    page.recording.prompts_open = Some(true);
                    page.processing.set_prompt(prompt, words);
                }));
            let own = "Use Splat’s own instructions";
            let unchanged = !processing.prompt_changed(prompt);
            let reset = Button::quiet(reset, own)
                .name(format!("{own}: {label}"))
                .blocked(unchanged.then_some("These are Splat’s own instructions."))
                .on_click(host.clicked(move |page| page.processing.reset_prompt(prompt)));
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
    page: &mut Page,
    host: &Host,
    slot: KeySlot,
    label: &'static str,
    caption: &'static str,
    focus: bool,
) -> AnyElement {
    let c = colors();
    let key = page.processing.key_view(slot);
    let empty = key.typing.trim().is_empty();
    let held = key.remove.as_ref().is_some_and(|row| row.temporary);
    let resumed = (held || !empty) && std::mem::take(&mut page.recording.reveal_key);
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
        .on_enter(host.on_act(move |page| {
            if page.processing.pasted_key(slot) {
                save(page);
            }
        }))
        .on_change(host.on_edit(move |page, words: &str| {
            if page.processing.edit_key(slot, key.revision, words) {
                page.recording.edited_key = Some(slot);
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
        status = status.child(remove_button(format!("{id}-remove"), label, remove, host).fit());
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
                    .on_click(host.clicked(move |page| page.processing.retry_key(slot))),
            );
        }
        column = column.child(message);
    }
    let reveal = focus || page.recording.edited_key == Some(slot);
    kit::reveal::revealed(column, reveal.then_some(kit::reveal::Align::Least))
}
