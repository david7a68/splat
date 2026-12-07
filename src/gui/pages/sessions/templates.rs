//! The templates view (`Sessions::templates_view`): the list of templates beside the shown one
//! (a built-in template read-only with `Customize`; a campaign template in an editor that saves
//! after a pause, with its menu's `Delete`), and the New template form.
use super::footer;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::*, px,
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
    let width = super::page_width(root, window, cx);
    let narrow = width < super::TWO_COLUMNS_FROM;
    let sessions = &mut root.app.sessions;
    let template = sessions.gv_template();
    if narrow && sessions.gv_templates_list_only() {
        return list(root, true, cx);
    }
    let editor = editor(root, template, cx);
    if narrow {
        let back = kit::Button::quiet("templates-all", "All templates")
            .icon(icons::HISTORY_BACK)
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.sessions.gv_set_templates_list_only(true);
                cx.notify();
            }));
        return div()
            .flex()
            .flex_col()
            .size_full()
            .child(back)
            .child(div().flex_1().min_h_0().child(editor))
            .into_any_element();
    }
    let list = list(root, false, cx);
    kit::Columns::new("template-columns")
        .column(
            super::LIST_WIDTH,
            super::LIST_MIN..super::LIST_MAX,
            div().size_full().pr(S).child(list),
        )
        .saved("template_list_panel")
        .rest(div().size_full().pl(S).child(editor))
        .into_any_element()
}

/// `Sessions` back to the notes, and the templates' rows. `alone`: the narrow page shows the
/// list in place of the template, so the list's footer holds a deleted template's Undo.
fn list(root: &mut SplatRoot, alone: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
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
    .rows(move |_| Rc::clone(&index), commands);
    let row_keys = keys.clone();
    let list = keys.fill(
        "template-list",
        "Templates",
        root,
        cx.processor(move |_root, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|at| {
                    let row = rows.get(at)?;
                    let press = row_keys.clone();
                    Some(
                        kit::two_line_row(
                            id(format!("template-row-{}", row.name)),
                            row.name.clone(),
                            row.kind,
                            row.selected,
                        )
                        .listed(press.listed())
                        .on_click(cx.listener(
                            move |root, _, window, cx| {
                                press.act(root, at, window, cx);
                            },
                        )),
                    )
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    let lines = if alone {
        root.app.sessions.gv_template_list_footer()
    } else {
        Vec::new()
    };
    let scope = kit::UndoScope::new("template-list");
    let footer = footer::lines(
        "template-list-footer",
        &scope,
        lines,
        Rc::new(|root, press, _, _| root.app.sessions.gv_draft_press(press, true)),
        cx,
    );
    scope
        .surface(div())
        .flex()
        .flex_col()
        .size_full()
        .child(
            kit::Button::quiet("templates-back", "Sessions")
                .icon(icons::HISTORY_BACK)
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.sessions.gv_show_notes();
                    cx.notify();
                })),
        )
        .child(kit::gap(S))
        .child(div().flex_1().min_h_0().child(list))
        .children(footer)
        .into_any_element()
}

/// What a template's row does from its keys and its menu: a campaign template's `Delete` (or
/// `Go back to built-in`), as its editor's menu offers it, with its Undo.
fn commands(root: &mut SplatRoot, name: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some(word) = root.app.sessions.gv_template_delete_word(name) else {
        return Vec::new();
    };
    // The bytes the row read now: a menu keeps its commands from when it opened, so a sync
    // edit after that keeps its words (`gv_delete_template_row`).
    let Some(read) = root.app.sessions.gv_template_read(name) else {
        return Vec::new();
    };
    let name = name.to_owned();
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            word,
            move |root: &mut SplatRoot, _, cx| {
                root.app
                    .sessions
                    .gv_delete_template_row(&name, read.clone());
                cx.notify();
            },
        )
        .destructive(),
    ]
}

/// The shown template, or the New template form; the template's results in its footer.
fn editor(
    root: &mut SplatRoot,
    template: Option<crate::sessions::page::gpui_facade::TemplateView>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let new_form = root.app.sessions.gv_new_template_name().map(str::to_owned);
    let body: AnyElement = if let Some(name) = new_form {
        let focus = std::mem::take(&mut root.pages.sessions.focus_template_name);
        new_template(name, root.app.sessions.gv_open_run(), focus, cx)
    } else if let Some(template) = template {
        let mut line = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(L)
            .min_h(Density::Scan.control())
            .child(kit::text(Type::Section, c.text, template.name.clone()).flex_1());
        let words: AnyElement = if let Some((path, words, state, word)) = template.file {
            let status = crate::sessions::page::Sessions::gv_template_status(&state);
            line = line.child(kit::status(&kit::Status::of(&status))).child(
                kit::MenuButton::new(
                    "template-more",
                    kit::Button::quiet("template-more-button", "More")
                        .name(format!("More actions for {}", template.name)),
                )
                .item(kit::MenuItem::new(word).on_click(cx.listener(
                    |root, _, _, cx| {
                        root.app.sessions.gv_delete_template();
                        cx.notify();
                    },
                ))),
            );
            // The pane's width, styled as the note's source is (the full pane, headings bold,
            // `{{…}}` muted).
            div()
                .key_context("SessionTemplate")
                .size_full()
                .child(
                    kit::TextEditor::new(id(format!("template-text-{}", path.display())), words)
                        .name("Template text")
                        .text_type(Type::Prose)
                        .markdown_source()
                        .fill()
                        .on_note_link(cx.listener(|root, target: &str, _, cx| {
                            let index = root.app.lookup.index();
                            root.app.sessions.gv_open_link(index.as_deref(), target);
                            cx.notify();
                        }))
                        .on_change(cx.listener(|root, words: &str, _, cx| {
                            root.app.sessions.gv_template_edited(words);
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            let read_only = kit::Status::new(icons::READ_ONLY, "Read-only", c.document.read_only);
            line = line.child(kit::status(&read_only)).child(
                kit::Button::secondary("template-customize", "Customize")
                    .name("Customize this template")
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.sessions.gv_customize_template();
                        cx.notify();
                    })),
            );
            kit::scroll_column(
                "template-built-in",
                div()
                    .max_w(theme::READER_MEASURE)
                    .child(source_read_only(template.built_in.unwrap_or_default())),
            )
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(S)
            .child(kit::help(
                "Splat fills {{number}}, {{title}}, {{date}}, {{date:YYYY-MM-DD}}, {{time}} and {{campaign}}. A template named for a World type, such as NPC, starts each new note of that type.",
            ))
            .child(line)
            .child(div().flex_1().min_h_0().child(words))
            .into_any_element()
    } else {
        div().into_any_element()
    };
    let lines = root.app.sessions.gv_draft_footer(true);
    let scope = kit::UndoScope::new("template");
    let footer = footer::lines(
        "template-footer",
        &scope,
        lines,
        Rc::new(|root, press, _, _| root.app.sessions.gv_draft_press(press, true)),
        cx,
    );
    scope
        .surface(div())
        .flex()
        .flex_col()
        .size_full()
        .child(div().flex_1().min_h_0().child(body))
        .when(!footer.is_empty(), |pane| {
            pane.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S)
                    .pt(S)
                    .border_t(theme::HAIRLINE_WIDTH)
                    .border_color(c.hairline)
                    .children(footer),
            )
        })
        .into_any_element()
}

/// `New template`: its name, Create template and Cancel.
fn new_template(
    name: String,
    run_open: bool,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let entity = cx.entity().downgrade();
    let blocked = name.trim().is_empty().then_some("Type a name first.");
    let field = kit::TextField::new("template-name", name)
        .name("Template name")
        .focus(focus)
        .on_change(cx.listener(|root, words: &str, _, cx| {
            root.app.sessions.gv_set_new_template_name(words);
            cx.notify();
        }))
        .on_enter(move |_, cx| {
            let _ = entity.update(cx, |root, cx| {
                root.app.sessions.gv_create_template();
                cx.notify();
            });
        });
    let create = if run_open {
        kit::Button::secondary("template-create", "Create template")
    } else {
        kit::Button::primary("template-create", "Create template")
    }
    .blocked(blocked)
    .on_click(cx.listener(|root, _, _, cx| {
        root.app.sessions.gv_create_template();
        cx.notify();
    }));
    div()
        .flex()
        .flex_col()
        .pl(L - S)
        .w(theme::FORM_WIDTH)
        .max_w_full()
        .child(kit::label("New template", 0))
        .child(kit::field(
            "Template name",
            Some("Starts with the title line only.".into()),
            None,
            field,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(create)
                .child(
                    kit::Button::quiet("template-cancel", "Cancel").on_click(cx.listener(
                        |root, _, _, cx| {
                            root.app.sessions.gv_cancel_new_template();
                            cx.notify();
                        },
                    )),
                ),
        )
        .children(blocked.map(|reason| kit::text(Type::Small, colors().muted, reason).pt(px(4.0))))
        .into_any_element()
}

/// A built-in template's words, read-only, with the looks the note's editor gives its source
/// (`kit::markdown_source`): headings bold, markup and `{{…}}` faint.
fn source_read_only(words: String) -> AnyElement {
    let c = colors();
    let highlights: Vec<_> = kit::markdown_source::style(&words)
        .decorations
        .into_iter()
        .map(|decoration| (decoration.range, decoration.style))
        .collect();
    kit::text(Type::Prose, c.text, "")
        .child(gpui::StyledText::new(words).with_highlights(highlights))
        .into_any_element()
}
