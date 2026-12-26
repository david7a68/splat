//! A creature, a spell or an item in a form: its values, and the words below them.
use super::reader::{editor_handle, follow_note};
use crate::gui::theme::{FORM_WIDTH, L, S, XL, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{self, FileId, FormFocus, Library};
use crate::lookup::{ContentIndex, NoteFile};
use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat::content::{form, layout::Flag};
use std::sync::Arc;

const REFUSED: &str = "A table cannot hold these words. Change them to save.";
const FIXED: &str = "The form cannot change this value. Change it in the Markdown.";
const SCORES: &str =
    "The modifier and the saving throw follow a new score. Change one of them in the Markdown.";

/// The room that a value needs beside another one.
const FIELD: Pixels = px(168.);
/// The least width of the words beside the values.
const WORDS: Pixels = px(400.);
/// The lines of the words below the values, when both share one column.
const ROWS: usize = 16;

fn value(
    library: &Library,
    field: &form::Field,
    flags: &[Flag],
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let label = field.label;
    let typed = library.typed(label);
    let shown = typed.map_or(field.value.as_str(), |(words, _)| words);
    let flag = || {
        let mut flags = flags.iter().filter(|flag| Some(flag.line) == field.line);
        flags.find_map(Flag::words).map(SharedString::from)
    };
    let refused = typed.is_some_and(|(_, refused)| refused);
    let warning = refused.then(|| REFUSED.into()).or_else(flag);
    let id = format!("library-field-{label}");
    let input = kit::TextField::new(id.clone(), shown.to_owned())
        .focus(focus)
        .disabled(field.fixed)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app.library.set_field(label, words);
        }));
    if field.choices.is_empty() {
        let help = field.fixed.then(|| FIXED.into());
        return input.field(label, warning, help);
    }
    let input = input.name(label).warning(warning.clone());
    let words = format!("Suggestions for {label}");
    let button = kit::IconButton::new(format!("{id}-suggest"), icons::DOWN, words);
    let menu = kit::MenuButton::new(format!("{id}-menu"), button);
    let menu = field.choices.iter().fold(menu, |menu, choice| {
        let set = kit::clicked(cx, |root: &mut SplatRoot| {
            root.app.library.set_field(label, choice);
        });
        let item = kit::MenuItem::new(*choice).checked(shown.eq_ignore_ascii_case(choice));
        menu.item(item.on_click(set))
    });
    kit::field(label, None, warning, menu.in_field(input))
}

/// The values, two on a line where they fit, and the six scores of a creature on one line.
fn values(library: &Library, focus: Option<&'static str>, cx: &mut Context<SplatRoot>) -> Div {
    let Some(draft) = library.parsed() else {
        return div();
    };
    let flags = draft.entry.as_ref().map_or(&[][..], |entry| &entry.flags);
    let mut value = |field: &form::Field| {
        let focus = focus == Some(field.label);
        value(library, field, flags, focus, cx)
    };
    let mut lines = |fields: &[form::Field]| {
        let line = kit::flex_row().w_full().flex_wrap().gap_x(L);
        line.children(fields.iter().map(|field| {
            let block = value(field).flex_1().min_w(FIELD);
            block.when(
                matches!(field.label, form::NAME | "Duration"),
                Styled::min_w_full,
            )
        }))
    };
    let score = |field: &form::Field| form::is_ability(field.label);
    let Some(start) = draft.fields.iter().position(score) else {
        return lines(&draft.fields);
    };
    let (first, rest) = draft.fields.split_at(start);
    let scores = rest.iter().take_while(|field| score(field)).count();
    let (scores, last) = rest.split_at(scores);
    let (first, last) = (lines(first), lines(last));
    let mut kept = Vec::new();
    for field in scores {
        for (kind, value) in ["modifier", "save"].into_iter().zip(&field.kept) {
            if let Some(value) = value {
                kept.push(format!("{} {kind} stays {value}.", field.label));
            }
        }
    }
    let help = if kept.is_empty() {
        SCORES.to_owned()
    } else {
        format!("{} Use Markdown to change a fixed value.", kept.join(" "))
    };
    let scores = scores
        .iter()
        .map(|field| value(field).pb(XS).flex_1().min_w_0());
    kit::v_flex()
        .w_full()
        .child(first)
        .child(kit::flex_row().w_full().gap_x(S).children(scores))
        .child(div().pb(L).child(kit::help(help)))
        .child(last)
}

/// The form of the open entry. Each column has its own scroll, so the place in the reader stays.
pub(super) fn form(
    root: &mut SplatRoot,
    file: &FileId,
    index: Option<&Arc<ContentIndex>>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let key = format!("form-{:?}-{}", file.0, file.1);
    let words = gpui::SharedString::from(root.app.library.form_words());
    let (handle, _) = editor_handle(root, &key, &words, window, cx);
    let library = &mut root.app.library;
    let focus = library.take_form_focus();
    let mut field = None;
    match focus {
        Some(FormFocus::Field(label)) => field = Some(label),
        Some(FormFocus::Words(at)) => {
            handle.show_words(words.clone(), window, cx);
            handle.focus(window, cx);
            at.into_iter().for_each(|at| handle.set_caret(at, cx));
        }
        None => {}
    }
    let id = ElementId::from(format!("library-words-{key}"));
    let revision = library.draft.revision();
    let draft = library.parsed();
    let entry = draft.as_ref().and_then(|draft| draft.entry.as_ref().ok());
    let caption = match entry.is_some_and(|entry| entry.kind == "creature") {
        true => "Traits, actions and other text",
        false => "Description",
    };
    let find = &root.pages.library.find;
    find.search_editor(&id, &words, revision, &handle, window, cx);
    let editor = kit::TextEditor::new(id, words)
        .handle(&handle)
        .name(caption)
        .follow_links(entry.map(NoteFile::of))
        .on_note_link(follow_note(index, cx))
        .on_change(cx.listener(|root, words: &str, _, cx| {
            root.app.library.set_form_words(words);
            cx.notify();
        }));
    let values = values(&root.app.library, field, cx);
    let beside = width >= FORM_WIDTH + XL + WORDS;
    let column = kit::v_flex().w_full().max_w(FORM_WIDTH).child(values);
    let form = kit::flex_row().size_full().gap(XL).pt(XS);
    if !beside {
        let column = column.child(kit::field(caption, None, None, editor.rows(ROWS)));
        return form
            .child(kit::scroll_column("library-form", column))
            .into_any_element();
    }
    let words = kit::v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .max_w(px(library::EDITOR_MAX_WIDTH))
        .gap(XS)
        .child(kit::secondary_text(caption))
        .child(div().flex_1().min_h_0().child(editor.fill()));
    let column = kit::scroll_column("library-form", column);
    form.child(div().w(FORM_WIDTH).h_full().flex_none().child(column))
        .child(words)
        .into_any_element()
}
