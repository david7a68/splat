//! The list of templates beside the open one: a built-in template to read, or a campaign
//! template in an editor.
use super::id;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::lookup::{ContentIndex, IndexRead, Lookup};
use crate::sessions::TemplateUse;
use crate::sessions::page::{NewTemplate, Sessions};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use splat_campaign::file_batch::Print;
use std::rc::Rc;
use theme::{Density, L, S, Type, colors};

// The previous index can still be on screen while a different set of types is on disk.
pub(super) fn current_types(lookup: &Lookup) -> Option<std::sync::Arc<ContentIndex>> {
    match lookup.index_read() {
        IndexRead::Current => lookup.index(),
        _ => None,
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let width = root.page_width(window, cx);
    let narrow = width < super::TWO_COLUMNS_FROM;
    let sessions = &root.app.sessions;
    let held = sessions.editor_draft(true).is_some() || sessions.gv_new_template_open();
    let list_only = narrow && sessions.templates_list_only;
    let fault = sessions.template_error().map(|why| {
        // Retry takes the list’s keyboard stop until its rows return.
        let focus = root.pages.sessions.template_keys.focus_handle(cx);
        let mut message =
            kit::Message::new(kit::Tone::Error, why.to_owned()).action(retry(cx).track(&focus));
        if held && list_only {
            let label = if sessions.gv_new_template_open() {
                "Return to new template"
            } else {
                "Return to editor"
            };
            message = message.action(kit::Button::quiet("template-return", label).on_click(
                kit::clicked(cx, |root| {
                    root.app.sessions.templates_list_only = false;
                    root.pages.sessions.focus_template = true;
                }),
            ));
        }
        message
    });
    let template = root.app.sessions.open_template();
    if list_only || (fault.is_some() && !held) {
        return list(root, fault, window, cx);
    }
    let editor = editor(root, template, window, cx);
    if narrow {
        let back = kit::Button::quiet("templates-all", "Templates")
            .name("All templates")
            .icon(icons::HISTORY_BACK)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.templates_list_only = true;
            }));
        return kit::v_flex()
            .size_full()
            .child(kit::button::flush_toolbar(back))
            .children(fault)
            .child(div().flex_1().min_h_0().child(editor))
            .into_any_element();
    }
    let list = list(root, fault, window, cx);
    let widths = super::LIST_MIN..super::LIST_MAX;
    let size = kit::EdgeColumn::list(kit::edge::TEMPLATES, super::LIST_WIDTH, widths);
    let editor = kit::v_flex()
        .size_full()
        .relative()
        .child(kit::results::prefer_column())
        .child(editor);
    kit::ListDetail::new("template-columns", size, list)
        .detail(editor)
        .into_any_element()
}

pub(super) fn delete(root: &mut SplatRoot, name: &str, seen: Option<Print>) {
    if let Some(plan) = root.app.sessions.template_deletion(name, seen) {
        let name = name.to_owned();
        root.delete_note(plan, move |root, plan| {
            root.app.sessions.delete_template(&name, seen, plan)
        });
    }
}

fn delete_word(name: &str) -> &'static str {
    let built_in = crate::sessions::BUILT_IN_TEMPLATES;
    match built_in.iter().any(|(other, _)| *other == name) {
        true => "Go back to built-in",
        false => "Delete",
    }
}

fn list(
    root: &mut SplatRoot,
    fault: Option<kit::Message>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pane = kit::Pane::new("template-list").header(back_to_sessions(cx).pb(S));
    if let Some(fault) = fault {
        return pane.child(fault).into_any_element();
    }
    let sessions = &root.app.sessions;
    let chosen = sessions.template.clone();
    let chosen = chosen.filter(|_| !sessions.gv_new_template_open());
    let index = current_types(&root.app.lookup);
    let (world, own): (Vec<_>, Vec<_>) = sessions
        .templates()
        .iter()
        .map(|template| (template, template.purpose(index.as_deref())))
        .partition(|(_, purpose)| *purpose == TemplateUse::World);
    let (unknown, own): (Vec<_>, Vec<_>) = own
        .into_iter()
        .partition(|(_, purpose)| *purpose == TemplateUse::NeedsTypes);
    let groups = [
        ("For sessions", own),
        ("For World notes", world),
        ("Type not checked", unknown),
    ];
    let mut names = Vec::new();
    let mut lines = Vec::new();
    for (title, templates) in groups.iter().filter(|(_, group)| !group.is_empty()) {
        names.push(None);
        lines.push(Err(kit::group_heading(title, 0, lines.is_empty())));
        for (template, purpose) in templates {
            let kind = match (&template.body, &template.path) {
                (Err(_), _) => "Cannot read",
                _ if *purpose == TemplateUse::Both => "Also for World notes",
                (_, Some(_)) => "Campaign",
                (_, None) => "Built-in",
            };
            names.push(Some(template.name.clone()));
            let (name, open) = (&template.name, chosen.as_ref() == Some(&template.name));
            let row_id = id(format!("template-row-{name}"));
            lines.push(Ok(kit::two_line_row(row_id, name.clone(), kind, open)));
        }
    }
    let own = sessions
        .templates()
        .iter()
        .filter(|t| t.path.is_some() && t.body.is_ok());
    let own: Vec<String> = own.map(|template| template.name.clone()).collect();
    let ids = names.iter().map(|name| Some(name.clone()?.into()));
    let index = Rc::new(kit::RowIndex::new(ids));
    let keys = kit::Keys::new(
        names.len(),
        names.len(),
        |root: &mut SplatRoot| &mut root.pages.sessions.template_keys,
        move |_| Rc::clone(&index),
        move |root: &mut SplatRoot, row, _, cx| {
            cx.notify();
            let name = names.get(row).and_then(Option::as_ref);
            name.is_some_and(|name| root.app.sessions.gv_choose_template(name))
        },
    )
    // While the form of a new one shows, the ring waits on the open template.
    .start_at(sessions.template.clone())
    .commands(|root, name| {
        let name = name.to_owned();
        let (word, seen) = (delete_word(&name), root.app.sessions.template_print(&name));
        let delete = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            delete(root, &name, seen);
            cx.notify();
        };
        let action = kit::RowAction::Delete;
        vec![kit::RowCommand::keyed(action, word, delete)]
    })
    .menus_on(move |name| own.iter().any(|own| own == name));
    let lines = lines.into_iter().enumerate().map(|(at, line)| match line {
        Ok(row) => row.bind(&keys, at, cx.weak_entity()).into(),
        Err(heading) => kit::list::Item::heading(heading),
    });
    let lines = lines.collect();
    let list = keys.column("template-list", "Templates", root, lines, window, cx);
    let list = kit::scroll_column("template-list-scroll", list);
    pane.fixed()
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

fn back_to_sessions(cx: &mut Context<SplatRoot>) -> gpui::Div {
    let back = kit::Button::quiet("templates-back", "Sessions")
        .icon(icons::HISTORY_BACK)
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_show_notes()));
    kit::button::flush_toolbar(back)
}

fn retry(cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("template-retry", "Try again").on_click(kit::clicked(cx, |root| {
        root.app.sessions.gv_retry_templates()
    }))
}

pub(super) fn read_fault(why: String, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::v_flex()
        .child(kit::Message::new(kit::Tone::Error, why))
        .child(kit::button::line([retry(cx)]))
}

fn editor(
    root: &mut SplatRoot,
    template: Option<String>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let new_form = root.app.sessions.new_template_form().cloned();
    let focus = std::mem::take(&mut root.pages.sessions.focus_template);
    let index = current_types(&root.app.lookup);
    let pane = if let Some(form) = new_form {
        kit::Pane::new("template").child(new_template(root, form, index.as_deref(), focus, cx))
    } else if let Some(name) = template {
        let listed = root.app.sessions.editor_template(&name);
        let purpose = listed.map(|template| template.purpose(index.as_deref()));
        let world = purpose == Some(TemplateUse::World);
        let own = listed.is_some_and(|template| template.path.is_some());
        let line = kit::h_flex()
            .gap(L)
            .min_h(Density::Scan.control())
            .child(kit::text(Type::Section, colors().text, name.clone()).flex_1());
        let (line, words) = match (
            root.app.sessions.editor_draft(true).is_some(),
            listed.map(|template| &template.body),
        ) {
            (true, _) => template_editor(root, line, (name, world), focus, window, cx),
            (false, Some(Ok(body))) if !own => {
                let muted = colors().document.read_only;
                let read_only = kit::Status::new(icons::READ_ONLY, "Read-only", muted);
                let customize = kit::Button::secondary("template-customize", "Customize")
                    .name("Customize this template")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_customize_template();
                        root.pages.sessions.focus_template = true;
                    }));
                let line = line.max_w(theme::READER_MEASURE);
                let line = line.child(kit::status(&read_only)).child(customize);
                let text = kit::markdown("template-preview", body.source.clone()).written();
                let text = div().max_w(theme::READER_MEASURE).child(text);
                let text = kit::scroll_column("template-built-in", text);
                (line, text.into_any_element())
            }
            (false, body) => {
                let why = body.and_then(|body| body.as_ref().err()).cloned();
                let why = why.unwrap_or_else(|| format!("Could not open {name}.md."));
                (line, read_fault(why, cx).into_any_element())
            }
        };
        let help = match purpose {
            Some(TemplateUse::World) => {
                "Each new World note of this type starts from this template."
            }
            Some(TemplateUse::Both) => SHARED,
            Some(TemplateUse::NeedsTypes) => "Check Lookup for the campaign’s World types.",
            _ => "A new session starts from one of these.",
        };
        let header = kit::v_flex().gap(S).pb(S);
        kit::Pane::editor("template", header.child(kit::help(help)).child(line), words)
    } else {
        kit::Pane::new("template")
    };
    pane.into_any_element()
}

const SHARED: &str = "World also uses this template. It fills the title, date, time and campaign. Only sessions fill the number.";

/// The fields that Splat fills in a new note, put in at the caret.
fn insert_field(
    world: bool,
    path: &Rc<std::path::Path>,
    handle: &kit::NoteHandle,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let fields = [
        ("Title", "{{title}}"),
        ("Number", "{{number}}"),
        ("Date", "{{date}}"),
        ("Time", "{{time}}"),
        ("Campaign", "{{campaign}}"),
    ];
    let fields = fields
        .into_iter()
        .filter(|field| !world || field.0 != "Number");
    let button = kit::Button::quiet("template-field", "Insert field").icon(icons::ADD);
    let menu = kit::MenuButton::new("template-field-menu", button);
    fields.fold(menu, |menu, (label, words)| {
        let (path, handle) = (path.clone(), handle.clone());
        let item = kit::MenuItem::new(label);
        menu.item(item.on_click(cx.listener(move |root, _, window, cx| {
            let draft = root.app.sessions.editor_draft(true);
            let Some(now) = draft.filter(|draft| *draft.path == *path) else {
                return;
            };
            let now = now.body.snapshot();
            handle.focus(window, cx);
            handle.follow(&now, window, cx);
            if let Some(edit) = handle.at_caret(now.revision, words, window, cx) {
                let sessions = &mut root.app.sessions;
                if let Some(now) = sessions.gv_template_insert(&path, now.revision, edit) {
                    handle.follow(&now, window, cx);
                }
            }
            cx.notify();
        })))
    })
}

fn template_editor(
    root: &mut SplatRoot,
    line: gpui::Div,
    (name, world): (String, bool),
    focus: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Div, AnyElement) {
    let Some(draft) = root.app.sessions.editor_draft(true) else {
        return (line, div().into_any_element());
    };
    let path = Rc::<std::path::Path>::from(draft.path.as_path());
    let now = draft.body.snapshot();
    let status = kit::status(&kit::Status::of(&Sessions::note_state_status(draft)));
    let id = id(format!("template-text-{}", path.display()));
    // The draft outlives this page. Keep its caret and scroll for the same scope as its folds.
    let editor = &mut root.pages.sessions.note.template_editor;
    let handle = editor
        .get_or(now.folds.scope(), || kit::NoteHandle::new("", window, cx))
        .clone();
    if focus {
        handle.follow(&now, window, cx);
        handle.focus(window, cx);
    }
    let toggle = handle.clone();
    let source = super::session::source_word(&handle, cx);
    let source = kit::Button::quiet("template-source", source)
        .hint("Switch between Markdown and Formatted (Ctrl+E)")
        .on_click(move |_, window, cx| {
            toggle.focus(window, cx);
            toggle.toggle_source(window, cx);
        });
    let fields = insert_field(world, &path, &handle, cx);
    let delete = kit::Button::quiet("template-delete", delete_word(&name))
        .blocked(root.app.sessions.template_action_blocked())
        .on_click(kit::clicked(cx, move |root| {
            let seen = root.app.sessions.template_print(&name);
            delete(root, &name, seen)
        }));
    let line = line.flex_wrap().child(status).child(fields);
    let line = line.child(source).child(delete);
    let (edited, stepped) = (path.clone(), path.clone());
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let host = crate::gui::links::Host::Template(path.clone());
    let links = crate::gui::links::note_links(root, cx, host);
    let editor = kit::NoteEditor::new(id, now, links)
        .handle(&handle)
        .name("Template text")
        .file(path)
        .fill()
        .on_note_link(super::note::follow_link(None, cx))
        .on_edit(move |edit, base, _, cx| {
            let edit = on_edit.update(cx, |root, cx| {
                let (applied, now) = root.app.sessions.gv_template_edit(&edited, base, edit)?;
                cx.notify();
                Some(kit::EditAnswer {
                    applied: Some(applied),
                    now,
                })
            });
            edit.ok().flatten()
        })
        .on_step(move |back, _, cx| {
            let step = on_step.update(cx, |root, cx| {
                let now = root.app.sessions.gv_template_step(&stepped, back)?;
                cx.notify();
                Some(now)
            });
            step.ok().flatten()
        })
        .into_any_element();
    let editor = super::note::with_comparison(root, editor, true);
    (line, editor)
}

pub(super) fn create_template(root: &mut SplatRoot) {
    root.app.sessions.gv_create_template();
    root.pages.sessions.focus_template = !root.app.sessions.gv_new_template_open();
}

fn new_template(
    root: &SplatRoot,
    form: NewTemplate,
    index: Option<&ContentIndex>,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let file = form.file();
    let shared = file
        .as_ref()
        .is_ok_and(|(name, _)| crate::sessions::world_template(index, name));
    let destination = file.and_then(|(name, _)| {
        if let Some(why) = root.app.sessions.template_action_blocked() {
            return Err(why.to_owned());
        }
        Ok(format!("{}/{name}.md", crate::sessions::TEMPLATES))
    });
    let (title, label, help) = match form.of_world {
        true => (
            "New template for World notes",
            "Type of note",
            "Each new World note of this type starts from the template.",
        ),
        false => (
            "New template for sessions",
            "Template name",
            if shared {
                SHARED
            } else {
                "Starts with the title line only."
            },
        ),
    };
    let create = kit::Button::primary("template-create", "Create template")
        .key_when("Ctrl+S", super::form::owns_save(root))
        .on_click(kit::clicked(cx, create_template));
    let cancel = kit::Button::quiet("template-cancel", "Cancel")
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.new_template = None
        }));
    let actions = kit::button::create_actions(cancel, create, destination);
    let field = kit::TextField::new("template-name", form.name)
        .name(label)
        .focus(focus)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.sessions.gv_set_new_template_name(words);
        }))
        .on_enter(kit::on_act(cx, create_template));
    super::form::controls(false, cx)
        .pl(L - S)
        .w(theme::FORM_WIDTH)
        .max_w_full()
        .child(kit::heading(Type::Heading, title, true))
        .child(kit::field(label, Some(help.into()), None, field))
        .child(actions)
        .into_any_element()
}
