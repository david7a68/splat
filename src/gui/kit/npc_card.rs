use crate::gui::{icons, kit, theme};
use gpui::{
    AnyElement, ElementId, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use std::sync::Arc;

pub(crate) type OnEnter = Box<dyn Fn(&mut Window, &mut gpui::App) + 'static>;

fn undo_reroll_button(id: impl Into<ElementId>) -> kit::Button {
    kit::Button::quiet(id, UNDO_REROLL).density(theme::Density::Read)
}

pub(crate) const UNDO_REROLL: &str = "Undo reroll";

fn name_problem(path: &Result<String, String>) -> Option<&str> {
    path.as_ref()
        .err()
        .map(String::as_str)
        .filter(|why| crate::world::entry_name_error(why))
}

fn destination(path: &Result<String, String>) -> AnyElement {
    use super::WithTooltip as _;
    use gpui::InteractiveElement as _;
    let (words, color) = match path {
        Ok(path) => (format!("Will save {path}"), theme::colors().muted),
        Err(words) => (words.clone(), theme::colors().result.warning),
    };
    // Keep the controls within reach even with a long folder or file name.
    kit::text(theme::Type::Small, color, words.clone())
        .line_clamp(2)
        .text_ellipsis()
        .id("npc-destination")
        .with_tooltip(words)
        .into_any_element()
}

pub(crate) fn controls(
    path: &Result<String, String>,
    actions: gpui::Div,
    names: Option<AnyElement>,
) -> gpui::Div {
    kit::v_flex()
        .gap(theme::XS)
        .when(name_problem(path).is_none(), |column| {
            column.child(destination(path))
        })
        .child(actions)
        .children(names.map(|action| {
            kit::wrapping_row()
                .gap(theme::S)
                .child(kit::secondary_text(crate::lookup::BUILT_IN_NAMES))
                .child(action)
        }))
}

pub(crate) fn sources(
    (link_id, problem_id): (&'static str, &'static str),
    sources: &[String],
    problems: &[splat_content_ui::npc_generator::TableProblem],
    cx: &gpui::Context<crate::gui::SplatRoot>,
    open: fn(&mut crate::gui::SplatRoot, &str),
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for (at, source) in sources.iter().enumerate() {
        let (kind, path) = source.split_once(": ").unwrap_or(("npc-name", source));
        let label = if kind == "npc-name" {
            "Names".to_owned()
        } else {
            crate::design::reader::human_label(kind)
        };
        let path = path.to_owned();
        rows.push(
            kit::wrapping_row()
                .gap(theme::XS)
                .child(kit::secondary_text(format!("{label} from")))
                .child(
                    kit::Link::new((link_id, at), path.clone())
                        .wrap()
                        .on_click(kit::clicked(cx, move |root| open(root, &path))),
                )
                .into_any_element(),
        );
    }
    for (at, problem) in problems.iter().enumerate() {
        let path = problem.path.clone();
        rows.push(
            div()
                .max_w(theme::READER_MEASURE)
                .child(
                    kit::Message::new(kit::Tone::Warning, problem.message.clone()).action(
                        kit::Button::secondary((problem_id, at), "Open note")
                            .name(format!("Open {}", problem.path))
                            .density(theme::Density::Read)
                            .hint(problem.marker.clone())
                            .on_click(kit::clicked(cx, move |root| open(root, &path))),
                    ),
                )
                .into_any_element(),
        );
    }
    rows
}

pub(crate) fn actions(
    [save_id, again_id, discard_id, undo_id]: [ElementId; 4],
    path: &Result<String, String>,
    shortcut: bool,
    save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    again: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    discard: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    undo: Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> gpui::Div {
    let density = theme::Density::Read;
    let save = kit::Button::primary(save_id, "Save NPC")
        .key_when("Ctrl+S", shortcut)
        .density(density)
        .blocked(path.as_ref().err().cloned())
        .on_click(save);
    let again = kit::Button::secondary(again_id, "Reroll all")
        .icon(icons::DICE)
        .density(density)
        .on_click(again);
    let discard = kit::Button::quiet(discard_id, "Discard")
        .density(density)
        .on_click(discard);
    kit::button::line(
        [discard, save, again]
            .into_iter()
            .chain(undo.map(|undo| undo_reroll_button(undo_id).on_click(undo))),
    )
}

pub(crate) fn held_row(name: &str, show: kit::Link) -> AnyElement {
    let c = theme::colors();
    let row = kit::wrapping_row()
        .gap(theme::S)
        .pb(theme::S)
        .child(kit::status(&kit::Status::new(
            icons::DRAFT,
            crate::world::UNSAVED_NPC,
            c.document.unsaved,
        )))
        .child(kit::body_text(name.to_owned()))
        .child(kit::text(theme::Type::Body, c.muted, "·"))
        .child(show);
    kit::target(row, format!("{}: {name}", crate::world::UNSAVED_NPC)).into_any_element()
}

pub(crate) fn npc_parts(
    (name_id, reroll_id): (ElementId, ElementId),
    npc: &splat_content_ui::npc_generator::Generated,
    path: &Result<String, String>,
    on_name: impl Fn(&str, &mut Window, &mut gpui::App) + 'static,
    on_enter: OnEnter,
    mut on_attribute: impl FnMut(usize) -> Box<dyn Fn(&str, &mut Window, &mut gpui::App) + 'static>,
    mut on_reroll: impl FnMut(
        splat_content_ui::npc_generator::Part,
    )
        -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> Vec<AnyElement> {
    use splat_content_ui::npc_generator::Part;
    let mut reroll = |part: Part, at: usize| {
        kit::Button::quiet(
            ElementId::NamedChild(Arc::new(reroll_id.clone()), at.to_string().into()),
            "Reroll",
        )
        .icon(icons::DICE)
        .density(theme::Density::Read)
        .name(format!("Reroll {}", part.label().to_lowercase()))
        .on_click(on_reroll(part))
    };
    let enter: super::OnAct = on_enter.into();
    let save = enter.clone();
    let row = |part: Part, field: AnyElement, action: kit::Button| {
        super::v_flex()
            .max_w(theme::FORM_WIDTH)
            .gap(theme::XS)
            .relative()
            .child(
                super::h_flex()
                    .h(theme::Density::Read.control())
                    .child(kit::secondary_text(part.label())),
            )
            .child(field)
            .child(div().absolute().top_0().right_0().child(action))
            .into_any_element()
    };
    let mut rows = vec![row(
        Part::Name,
        kit::TextField::new(name_id, npc.name.clone())
            .name("NPC name")
            .warning(name_problem(path).map(|why| why.to_owned().into()))
            .on_change(on_name)
            .on_enter(move |window, cx| save(window, cx))
            .into_any_element(),
        reroll(Part::Name, 0),
    )];
    if name_problem(path).is_some() {
        rows.push(destination(path));
    }
    for (at, part) in Part::ALL.into_iter().enumerate().skip(1) {
        let id = ElementId::NamedChild(Arc::new(reroll_id.clone()), part.label().into());
        rows.push(row(
            part,
            kit::TextEditor::new(id, npc.part(part).to_owned())
                .name(format!("NPC {}", part.label().to_lowercase()))
                .wrapped_line(enter.clone())
                .on_change(on_attribute(at - 1))
                .into_any_element(),
            reroll(part, at),
        ));
    }
    rows
}
