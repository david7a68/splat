//! A generated NPC on a card that holds it (World's, Lookup's, a note editor's `/` card): its
//! parts, each with its own Reroll (`npc_parts`), and the card's `Undo reroll all`
//! (`undo_reroll_button`). One part, so the three cards draw them alike.
use crate::gui::{icons, kit, theme};
use gpui::{
    AnyElement, ElementId, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use std::sync::Arc;

/// What Enter in the name field does (a card that saves on Enter).
pub(crate) type OnEnter = Box<dyn Fn(&mut Window, &mut gpui::App) + 'static>;

/// `Undo reroll all` on a card that holds a generated NPC (World's, Lookup's, a session note's
/// `/` menu), while its `npc_generator::RerollUndo` holds the NPC from before: it brings that
/// NPC back. The next roll or change of the card, and its close, take it away.
pub(crate) fn undo_reroll_button(id: impl Into<ElementId>) -> kit::Button {
    kit::Button::quiet(id, UNDO_REROLL).density(theme::Density::Read)
}

/// The words of `undo_reroll_button`.
pub(crate) const UNDO_REROLL: &str = "Undo reroll all";

/// A generated NPC's parts, as each card that holds one draws them (World's, Lookup's, a session
/// note's `/` menu): its name in a field the DM can change, then each attribute; each part with
/// its own `Reroll`, which rolls that part again and keeps the others (`npc_generator::Move`).
/// `ids` are the name field's id and the rerolls' id stem.
pub(crate) fn npc_parts(
    (name_id, reroll_id): (ElementId, ElementId),
    npc: &splat_content_ui::npc_generator::Generated,
    on_name: impl Fn(&str, &mut Window, &mut gpui::App) + 'static,
    on_enter: Option<OnEnter>,
    mut on_reroll: impl FnMut(
        splat_content_ui::npc_generator::Part,
    )
        -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> Vec<AnyElement> {
    use splat_content_ui::npc_generator::Part;
    let c = theme::colors();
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
    let mut rows = vec![
        kit::field(
            "Name",
            None,
            None,
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .child(
                    div().flex_1().min_w_0().max_w(theme::FORM_WIDTH).child(
                        kit::TextField::new(name_id, npc.name.clone())
                            .name("NPC name")
                            .on_change(on_name)
                            .when_some(on_enter, |field, on_enter| {
                                field.on_enter(move |window, cx| on_enter(window, cx))
                            }),
                    ),
                )
                .child(reroll(Part::Name, 0)),
        )
        .into_any_element(),
    ];
    for (at, part) in Part::ALL.into_iter().enumerate().skip(1) {
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .child(div().flex_1().min_w_0().child(kit::text(
                    theme::Type::Body,
                    c.text,
                    format!("{}: {}", part.label(), npc.part(part)),
                )))
                .child(reroll(part, at))
                .into_any_element(),
        );
    }
    rows
}
