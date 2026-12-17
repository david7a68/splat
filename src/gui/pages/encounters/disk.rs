//! A draft whose file changed on disk: in the editor's place, its
//! facts as warnings, the choices after the last one, what differs part by part,
//! then the draft beside the file.
use crate::gui::theme::{Density, S, Type, XXL, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, div};
use splat_encounters_ui::encounters::model::DiskView;

/// The owning editor decides how to keep or discard this draft.
pub(super) fn view(
    id: &'static str,
    disk: &DiskView,
    choose: impl Fn(&mut SplatRoot, crate::design::DraftChoice) + 'static,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let choose = cx.listener(move |root, choice: &crate::design::DraftChoice, _, cx| {
        choose(root, *choice);
        cx.notify();
    });
    let mut block = kit::v_flex().gap(S);
    for fact in &disk.facts {
        block = block.child(kit::Message::new(kit::Tone::Warning, fact.clone()));
    }
    block = block.child(
        kit::Message::new(kit::Tone::Warning, disk.last.clone())
            .copy_draft(format!("{id}-copy"), disk.draft.clone())
            .draft_choices(
                (
                    ElementId::Name(format!("{id}-keep").into()),
                    disk.keep.clone(),
                ),
                (
                    ElementId::Name(format!("{id}-lose").into()),
                    disk.lose.clone(),
                ),
                if disk.disk.is_none() {
                    kit::outcome::DraftRisk::Missing
                } else if disk.reload_loses_draft {
                    kit::outcome::DraftRisk::Both
                } else {
                    kit::outcome::DraftRisk::Write
                },
                choose,
            ),
    );
    if !disk.differences.is_empty() {
        let mut parts = kit::v_flex()
            .pt(S)
            .child(kit::text::group_label("Changes to your draft", 0));
        for (label, words) in &disk.differences {
            parts = parts.child(
                kit::flex_row()
                    .items_start()
                    .child(div().flex_none().w(XXL * 3.0 + S).child(kit::text(
                        Type::Strong,
                        c.text,
                        label.clone(),
                    )))
                    .child(div().flex_1().min_w_0().child(kit::text(
                        Type::Body,
                        c.text,
                        words.clone(),
                    ))),
            );
        }
        block = block.child(parts);
    }
    if let Some((_, text)) = &disk.disk {
        let comparison = kit::DraftComparison::new(
            ElementId::Name(format!("{id}-comparison").into()),
            disk.draft.clone(),
            text.clone(),
        )
        .compare_with(DiskView::compare)
        .source();
        block = block.child(
            kit::QuietSection::new(
                ElementId::Name(format!("{id}-source").into()),
                "Compare source text",
            )
            .child(kit::help(
                "This includes differences in spacing and formatting.",
            ))
            .children_when_open(move |window, _| {
                // Leave room for the warning, choices, summary and disclosure.
                let reserve = Density::Read.row() * 9.0;
                let height = (window.viewport_size().height - reserve).max(reserve);
                vec![
                    kit::target(div().h(height).child(comparison), "Encounter comparison")
                        .into_any_element(),
                ]
            }),
        );
    }
    kit::scroll_column(id, block).into_any_element()
}
