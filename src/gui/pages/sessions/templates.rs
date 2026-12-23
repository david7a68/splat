//! The list of templates beside the open one: a built-in template to read, or a campaign
//! template in an editor.
use super::id;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::Sessions;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use std::rc::Rc;
use theme::{Density, L, S, Type, colors};

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let width = root.page_width(window, cx);
    let narrow = width < super::TWO_COLUMNS_FROM;
    let template = root.app.sessions.open_template();
    if narrow && root.app.sessions.templates_list_only {
        return list(root, cx);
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
            .child(kit::button::inset_toolbar(back))
            .child(div().flex_1().min_h_0().child(editor))
            .into_any_element();
    }
    let list = list(root, cx);
    let widths = super::LIST_MIN..super::LIST_MAX;
    let size = kit::EdgeColumn::list(kit::edge::TEMPLATES, super::LIST_WIDTH, widths);
    kit::ListDetail::new("template-columns", size, list)
        .detail(editor)
        .into_any_element()
}

fn delete_word(name: &str) -> &'static str {
    let built_in = crate::sessions::BUILT_IN_TEMPLATES;
    match built_in.iter().any(|(other, _)| *other == name) {
        true => "Go back to built-in",
        false => "Delete",
    }
}

fn list(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let sessions = &root.app.sessions;
    let chosen = sessions.template.clone();
    let chosen = chosen.filter(|_| !sessions.gv_new_template_open());
    let rows: Rc<[(String, &str)]> = (sessions.templates.iter())
        .map(|template| {
            let kind = match (&template.body, &template.path) {
                (Err(_), _) => "Cannot read",
                (_, Some(_)) => "Campaign",
                (_, None) => "Built-in",
            };
            (template.name.clone(), kind)
        })
        .collect();
    let names = rows.iter().map(|(name, _)| Some(name.clone().into()));
    let index = Rc::new(kit::RowIndex::new(names));
    let (shown, kinds) = (Rc::clone(&rows), Rc::clone(&rows));
    let keys = kit::Keys::new(
        rows.len(),
        rows.len(),
        |root: &mut SplatRoot| &mut root.pages.sessions.template_keys,
        move |root: &mut SplatRoot, row, _, cx| {
            cx.notify();
            let name = shown.get(row).map(|(name, _)| name);
            name.is_some_and(|name| root.app.sessions.gv_choose_template(name))
        },
    )
    .start_at(chosen.clone())
    .rows(
        move |_| Rc::clone(&index),
        |root, name| {
            let name = name.to_owned();
            let (word, seen) = (delete_word(&name), root.app.sessions.template_print(&name));
            let delete =
                move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
                    root.app.sessions.gv_delete_template(&name, seen);
                    cx.notify();
                };
            let action = kit::RowAction::Delete;
            vec![kit::RowCommand::keyed(action, word, delete)]
        },
    )
    .menus_on(move |name| {
        let own = |(row, kind): &(String, &str)| *row == name && *kind == "Campaign";
        kinds.iter().any(own)
    });
    let row_keys = keys.clone();
    let draw = move |_: &mut SplatRoot,
                     range: std::ops::Range<usize>,
                     _: &mut Window,
                     cx: &mut Context<SplatRoot>| {
        let row = |at: usize| {
            let (name, kind) = rows.get(at)?;
            let open = chosen.as_ref() == Some(name);
            let row = kit::two_line_row(
                id(format!("template-row-{name}")),
                name.clone(),
                *kind,
                open,
            );
            Some(row.bind(&row_keys, at, cx.weak_entity()))
        };
        range.filter_map(row).collect::<Vec<_>>()
    };
    let list = keys.fill("template-list", "Templates", root, cx.processor(draw), cx);
    let back = kit::Button::quiet("templates-back", "Sessions")
        .icon(icons::HISTORY_BACK)
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_show_notes()));
    kit::Pane::form("template-list")
        .fixed()
        .header(kit::button::inset_toolbar(back).pb(S))
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

pub(super) fn read_fault(why: String, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::v_flex()
        .child(kit::Message::new(kit::Tone::Error, why))
        .child(kit::button::line([kit::Button::quiet(
            "template-retry",
            "Try again",
        )
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.gv_retry_templates()
        }))]))
}

fn editor(
    root: &mut SplatRoot,
    template: Option<String>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let new_form = root.app.sessions.gv_new_template_name().map(str::to_owned);
    let focus = std::mem::take(&mut root.pages.sessions.focus_template);
    let pane = if let Some(name) = new_form {
        let owns_save = super::form::owns_save(root);
        kit::Pane::form("template").child(new_template(name, focus, owns_save, cx))
    } else if let Some(name) = template {
        let listed = root.app.sessions.listed_template(&name).cloned();
        let own = listed
            .as_ref()
            .is_some_and(|template| template.path.is_some());
        let line = kit::h_flex()
            .gap(L)
            .min_h(Density::Scan.control())
            .child(kit::text(Type::Section, colors().text, name.clone()).flex_1());
        let (line, words) = match (
            root.app.sessions.editor_draft(true).is_some(),
            listed.map(|template| template.body),
        ) {
            (true, _) => template_editor(root, line, name.clone(), focus, window, cx),
            (false, Some(Ok(body))) if !own => {
                let muted = colors().document.read_only;
                let read_only = kit::Status::new(icons::READ_ONLY, "Read-only", muted);
                let customize = kit::Button::secondary("template-customize", "Customize")
                    .name("Customize this template")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_customize_template()
                    }));
                let line = line.max_w(theme::READER_MEASURE);
                let line = line.child(kit::status(&read_only)).child(customize);
                let text = kit::markdown("template-preview", body.source).written();
                let text = div().max_w(theme::READER_MEASURE).child(text);
                let text = kit::scroll_column("template-built-in", text);
                (line, text.into_any_element())
            }
            (false, body) => {
                let why = body.and_then(Result::err);
                let why = why.unwrap_or_else(|| format!("Could not open {name}.md."));
                (line, read_fault(why, cx).into_any_element())
            }
        };
        let help = if of_world(root, &name) {
            "World fills {{title}}, {{date}}, {{date:YYYY-MM-DD}} and {{time}} for each new note of this type."
        } else {
            "Splat fills {{title}}, {{number}}, {{date}}, {{time}} and {{campaign}} in each new session."
        };
        let header = kit::v_flex().gap(S).pb(S);
        kit::Pane::editor("template", header.child(kit::help(help)).child(line), words)
    } else {
        kit::Pane::form("template")
    };
    pane.into_any_element()
}

/// The template is for a type of World note: one of Splat's, or one that the notes here use.
fn of_world(root: &SplatRoot, name: &str) -> bool {
    use crate::world::WorldType;
    let types = root.app.lookup.custom_types();
    let own = types.and_then(|(_, types)| types.place(&WorldType::from_words(name)));
    own.is_some() || crate::sessions::world_template(name)
}

/// The fields that Splat fills in a new note, put in at the caret.
fn insert_field(
    world: bool,
    path: &Rc<std::path::Path>,
    handle: &kit::NoteHandle,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let fields: &[(&'static str, &'static str)] = match world {
        true => &[
            ("Title", "{{title}}"),
            ("Date", "{{date}}"),
            ("Time", "{{time}}"),
        ],
        false => &[
            ("Title", "{{title}}"),
            ("Number", "{{number}}"),
            ("Date", "{{date}}"),
            ("Time", "{{time}}"),
            ("Campaign", "{{campaign}}"),
        ],
    };
    let button = kit::Button::quiet("template-field", "Insert field").icon(icons::ADD);
    let menu = kit::MenuButton::new("template-field-menu", button);
    fields.iter().fold(menu, |menu, (label, words)| {
        let (path, handle) = (path.clone(), handle.clone());
        let item = kit::MenuItem::new(*label);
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
    name: String,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Div, AnyElement) {
    let Some(draft) = root.app.sessions.editor_draft(true) else {
        return (line, div().into_any_element());
    };
    let path = Rc::<std::path::Path>::from(draft.path.as_path());
    let now = draft.body.snapshot();
    let status = kit::status(&kit::Status::of(&Sessions::note_state_status(&draft.state)));
    let id = id(format!("template-text-{}", path.display()));
    let handle = window
        .use_keyed_state(id.clone(), cx, |window, cx| {
            kit::NoteHandle::new("", window, cx)
        })
        .read(cx)
        .clone();
    if focus {
        handle.follow(&now, window, cx);
        handle.focus(window, cx);
    }
    let toggle = handle.clone();
    let source = if handle.is_source(cx) {
        "Formatted"
    } else {
        "Source"
    };
    let source = kit::Button::quiet("template-source", source)
        .hint("Switch between Source and Formatted (Ctrl+E)")
        .on_click(move |_, window, cx| {
            toggle.focus(window, cx);
            toggle.toggle_source(window, cx);
        });
    let fields = insert_field(of_world(root, &name), &path, &handle, cx);
    let delete = kit::Button::quiet("template-delete", delete_word(&name)).on_click(kit::clicked(
        cx,
        move |root| {
            let seen = root.app.sessions.template_print(&name);
            root.app.sessions.gv_delete_template(&name, seen)
        },
    ));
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
    let editor = super::note::with_comparison(root, editor, true, cx);
    (line, editor)
}

pub(super) fn create_template(root: &mut SplatRoot) {
    root.app.sessions.gv_create_template();
    root.pages.sessions.focus_template = !root.app.sessions.gv_new_template_open();
}

fn new_template(
    name: String,
    focus: bool,
    owns_save: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let stem = crate::sessions::file_safe(&name);
    let destination = if stem.is_empty() {
        Err("Type a name first.".to_owned())
    } else {
        Ok(format!("{}/{stem}.md", crate::sessions::TEMPLATES))
    };
    let create = kit::Button::primary("template-create", "Create template")
        .key_when("Ctrl+S", owns_save)
        .on_click(kit::clicked(cx, create_template));
    let cancel = kit::Button::quiet("template-cancel", "Cancel")
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.new_template = None
        }));
    let actions = kit::button::create_actions(cancel, create, destination);
    let field = kit::TextField::new("template-name", name)
        .name("Template name")
        .focus(focus)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.sessions.gv_set_new_template_name(words);
        }))
        .on_enter(kit::on_act(cx, create_template));
    super::form::controls(cx)
        .pl(L - S)
        .w(theme::FORM_WIDTH)
        .max_w_full()
        .child(kit::heading(Type::Heading, "New template", true))
        .child(kit::field(
            "Template name",
            Some("Starts with the title line only.".into()),
            None,
            field,
        ))
        .child(actions)
        .into_any_element()
}
