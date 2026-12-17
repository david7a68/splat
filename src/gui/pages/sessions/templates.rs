//! The templates view (`Sessions::templates_view`): the list of templates beside the shown one
//! (a built-in template read-only with `Customize`; a campaign template in an editor that saves
//! after a pause, with `Delete`), and the New template form.
use super::footer;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use std::rc::Rc;
use theme::{Density, L, S, Type, colors};

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let width = root.page_width(window, cx);
    let narrow = width < super::TWO_COLUMNS_FROM;
    let sessions = &mut root.app.sessions;
    let template = sessions.gv_template();
    if narrow && sessions.gv_templates_list_only() {
        return list(root, true, window, cx);
    }
    let editor = editor(root, template, window, cx);
    if narrow {
        let back = kit::Button::quiet("templates-all", "Templates")
            .name("All templates")
            .icon(icons::HISTORY_BACK)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.gv_set_templates_list_only(true);
            }));
        return kit::v_flex()
            .size_full()
            .child(kit::button::inset_toolbar(back))
            .child(div().flex_1().min_h_0().child(editor))
            .into_any_element();
    }
    let list = list(root, false, window, cx);
    let size = kit::ListSize::new(
        kit::edge::TEMPLATES,
        super::LIST_WIDTH,
        super::LIST_MIN..super::LIST_MAX,
    );
    kit::ListDetail::new("template-columns", size, list)
        .detail(editor)
        .into_any_element()
}

/// `Sessions` back to the notes, and the templates' rows. `alone`: the narrow page shows the
/// list in place of the template, so the list's footer holds a deleted template's Undo.
fn list(
    root: &mut SplatRoot,
    alone: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let rows = Rc::new(root.app.sessions.gv_template_rows());
    // A list of templates is small (exempt from the scale rules): its index is built with it.
    let index = Rc::new(kit::RowIndex::new(
        rows.iter()
            .map(|row| Some(SharedString::from(row.name.clone()))),
    ));
    let open = rows
        .iter()
        .find(|row| row.selected)
        .map(|row| row.name.clone());
    // The templates as a key list (`kit::Keys`): Up and Down move, Enter shows the template,
    // Delete deletes a campaign template (with its Undo), and the row's menu lists it.
    let editable: std::collections::HashSet<_> = rows
        .iter()
        .filter(|row| row.editable)
        .map(|row| row.name.clone())
        .collect();
    let shown = Rc::clone(&rows);
    let keys = kit::Keys::new(
        rows.len(),
        rows.len(),
        |root: &mut SplatRoot| &mut root.pages.sessions.template_keys,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(template) = shown.get(row) {
                root.app.sessions.gv_choose_template(&template.name);
                cx.notify();
            }
        },
    )
    .start_at(open)
    .row_menus(
        move |_| Rc::clone(&index),
        move |name| editable.contains(name.as_str()).then(|| name.clone()),
        |root, name| commands(root, &name),
    );
    let row_keys = keys.clone();
    let list = keys.fill(
        "template-list",
        "Templates",
        root,
        cx.processor(move |_root, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|at| {
                    let row = rows.get(at)?;
                    Some(
                        kit::two_line_row(
                            id(format!("template-row-{}", row.name)),
                            row.name.clone(),
                            row.kind,
                            row.selected,
                        )
                        .bind(&row_keys, at, cx.weak_entity()),
                    )
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    let history = kit::messages::Footer::new("template-list-footer", window, cx);
    let lines = if alone {
        root.app.sessions.gv_template_list_footer(&history.frame)
    } else {
        Vec::new()
    };
    let scope = kit::UndoScope::new("template-list");
    let footer = footer::lines(
        history,
        &scope,
        lines,
        Rc::new(|root, press, _, _| root.app.sessions.gv_draft_press(press, true)),
        cx,
    );
    let back = kit::Button::quiet("templates-back", "Sessions")
        .icon(icons::HISTORY_BACK)
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.gv_show_notes();
        }));
    kit::Pane::form("template-list", &scope)
        .fixed()
        .header(kit::button::inset_toolbar(back).pb(S))
        .child(div().flex_1().min_h_0().child(list))
        .messages(footer)
        .into_any_element()
}

/// What a template's row does from its keys and its menu: a campaign template's `Delete` (or
/// `Go back to built-in`), as its editor offers it, with its Undo.
fn commands(root: &mut SplatRoot, name: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some(delete) = root.app.sessions.gv_template_delete(name) else {
        return Vec::new();
    };
    vec![kit::RowCommand::keyed(
        kit::RowAction::Delete,
        delete.word,
        move |root: &mut SplatRoot, _, cx| {
            root.app.sessions.gv_delete_template(&delete);
            cx.notify();
        },
    )]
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

/// The shown template, or the New template form; the template's results in its footer.
fn editor(
    root: &mut SplatRoot,
    template: Option<crate::sessions::page::gpui_facade::TemplateView>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let new_form = root.app.sessions.gv_new_template_name().map(str::to_owned);
    let focus = std::mem::take(&mut root.pages.sessions.focus_template);
    let scope = kit::UndoScope::new("template");
    let pane = if let Some(name) = new_form {
        kit::Pane::form("template", &scope).child(new_template(
            name,
            focus,
            super::form::owns_save(root),
            cx,
        ))
    } else if let Some(template) = template {
        let mut line = kit::h_flex()
            .gap(L)
            .min_h(Density::Scan.control())
            .child(kit::text(Type::Section, c.text, template.name.clone()).flex_1());
        let words: AnyElement = if let Some((path, now, state, delete)) = template.file {
            let status = crate::sessions::page::Sessions::note_state_status(&state);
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
            let source = handle.is_source(cx);
            let toggle = handle.clone();
            line =
                line.flex_wrap()
                    .child(kit::status(&kit::Status::of(&status)))
                    .child(
                        kit::Button::quiet(
                            "template-source",
                            if source { "Formatted" } else { "Source" },
                        )
                        .hint("Switch between Source and Formatted (Ctrl+E)")
                        .on_click(move |_, window, cx| {
                            toggle.focus(window, cx);
                            toggle.toggle_source(window, cx);
                        }),
                    )
                    .child(kit::Button::quiet("template-delete", delete.word).on_click(
                        kit::clicked(cx, move |root| {
                            root.app.sessions.gv_delete_template(&delete)
                        }),
                    ));
            let path = Rc::<std::path::Path>::from(path);
            let edited = path.clone();
            let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
            let revision = now.revision;
            let editor = kit::NoteEditor::new(
                id,
                now,
                crate::gui::links::note_links(
                    root,
                    cx,
                    crate::gui::links::Host::Template(path.clone()),
                ),
            )
            .handle(&handle)
            .name("Template text")
            .file(path.clone())
            .fill()
            .on_note_link(super::note::follow_link(None, cx))
            .on_edit(move |edit, base, _, cx| {
                on_edit
                    .update(cx, |root, cx| {
                        let (applied, now) =
                            root.app.sessions.gv_template_edit(&edited, base, edit)?;
                        cx.notify();
                        Some(kit::EditAnswer {
                            applied: Some(applied),
                            now,
                        })
                    })
                    .ok()
                    .flatten()
            })
            .on_step(move |back, _, cx| {
                on_step
                    .update(cx, |root, cx| {
                        let now = root.app.sessions.gv_template_step(&path, back)?;
                        cx.notify();
                        Some(now)
                    })
                    .ok()
                    .flatten()
            })
            .into_any_element();
            super::note::with_comparison(
                root,
                editor,
                &handle,
                revision,
                super::note::CompareIn::Template,
                cx,
            )
        } else if let Some(body) = template.built_in {
            let read_only = kit::Status::new(icons::READ_ONLY, "Read-only", c.document.read_only);
            line = line
                .max_w(theme::READER_MEASURE)
                .child(kit::status(&read_only))
                .child(
                    kit::Button::secondary("template-customize", "Customize")
                        .name("Customize this template")
                        .on_click(kit::clicked(cx, |root| {
                            root.app.sessions.gv_customize_template();
                        })),
                );
            kit::scroll_column(
                "template-built-in",
                div()
                    .max_w(theme::READER_MEASURE)
                    .child(kit::markdown("template-preview", body).written()),
            )
            .into_any_element()
        } else {
            read_fault(
                template
                    .fault
                    .unwrap_or_else(|| format!("Could not open {}.md.", template.name)),
                cx,
            )
            .into_any_element()
        };
        let help = if crate::sessions::world_template(&template.name) {
            "World fills {{title}}, {{date}}, {{date:YYYY-MM-DD}} and {{time}} for each new note of this type."
        } else {
            "World uses a template named for the type and replaces the default session heading. Use {{title}}, {{date}}, {{date:YYYY-MM-DD}} and {{time}}. Only sessions fill {{number}} and {{campaign}}."
        };
        let header = kit::v_flex()
            .gap(S)
            .pb(S)
            .child(kit::help(help))
            .child(line);
        kit::Pane::editor("template", &scope, header, words)
    } else {
        kit::Pane::form("template", &scope)
    };
    let history = kit::messages::Footer::new("template-footer", window, cx);
    let lines = root.app.sessions.gv_draft_footer(&history.frame, true);
    let footer = footer::lines(
        history,
        &scope,
        lines,
        Rc::new(|root, press, _, _| root.app.sessions.gv_draft_press(press, true)),
        cx,
    );
    pane.messages(footer).into_any_element()
}

pub(super) fn create_template(root: &mut SplatRoot) {
    root.app.sessions.gv_create_template();
    root.pages.sessions.focus_template = !root.app.sessions.gv_new_template_open();
}

/// `New template`: its name, Create template and Cancel.
fn new_template(
    name: String,
    focus: bool,
    owns_save: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let entity = cx.entity().downgrade();
    let stem = crate::sessions::file_safe(&name);
    let destination = if stem.is_empty() {
        Err("Type a name first.".to_owned())
    } else {
        Ok(format!("{}/{stem}.md", crate::sessions::TEMPLATES))
    };
    let create = kit::Button::primary("template-create", "Create template")
        .key_when("Ctrl+S", owns_save)
        .on_click(kit::clicked(cx, create_template));
    let actions = if name.is_empty() {
        kit::button::create_actions(
            kit::Button::quiet("template-cancel", "Cancel").on_click(kit::clicked(cx, |root| {
                root.app.sessions.gv_cancel_new_template()
            })),
            create,
            destination,
        )
    } else {
        kit::button::create_actions(
            kit::MenuButton::new(
                "template-discard-menu",
                kit::Button::quiet("template-cancel", "Discard draft…"),
            )
            .item(kit::MenuItem::new("Keep the draft").on_click(|_, _, _| {}))
            .item(
                kit::MenuItem::new("Discard template name")
                    .destructive()
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_cancel_new_template()
                    })),
            ),
            create,
            destination,
        )
    };
    let field = kit::TextField::new("template-name", name)
        .name("Template name")
        .focus(focus)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.sessions.gv_set_new_template_name(words);
        }))
        .on_enter(move |_, cx| {
            let _ = entity.update(cx, |root, cx| {
                create_template(root);
                cx.notify();
            });
        });
    super::form::controls(cx)
        .pl(L - S)
        .w(theme::FORM_WIDTH)
        .max_w_full()
        .child(kit::heading(kit::Heading::Panel("New template"), true))
        .child(kit::field(
            "Template name",
            Some("Starts with the title line only.".into()),
            None,
            field,
        ))
        .child(actions)
        .into_any_element()
}
