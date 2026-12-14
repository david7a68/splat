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
fn undo_reroll_button(id: impl Into<ElementId>) -> kit::Button {
    kit::Button::quiet(id, UNDO_REROLL).density(theme::Density::Read)
}

/// The words of `undo_reroll_button`.
pub(crate) const UNDO_REROLL: &str = "Undo reroll all";

/// Each card reports the proposed file or its current problem next to Save.
pub(crate) fn destination(path: &Result<String, String>) -> AnyElement {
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

/// The hosts own the draft and its actions. Keep the controls and their order here so
/// that showing Undo never moves Discard sideways.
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
        [save, again, discard]
            .into_iter()
            .chain(undo.map(|undo| undo_reroll_button(undo_id).on_click(undo))),
    )
}

/// The held draft has the same order above each reader.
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

/// A generated NPC's parts, as each card that holds one draws them (World's, Lookup's, a session
/// note's `/` menu): its name in a field the DM can change, then each attribute; each part with
/// its own `Reroll`, which rolls that part again and keeps the others (`npc_generator::Move`).
/// `ids` are the name field's id and the rerolls' id stem.
pub(crate) fn npc_parts(
    (name_id, reroll_id): (ElementId, ElementId),
    npc: &splat_content_ui::npc_generator::Generated,
    on_name: impl Fn(&str, &mut Window, &mut gpui::App) + 'static,
    on_enter: Option<OnEnter>,
    mut on_attribute: impl FnMut(usize) -> Box<dyn Fn(&str, &mut Window, &mut gpui::App) + 'static>,
    mut on_reroll: impl FnMut(
        splat_content_ui::npc_generator::Part,
    )
        -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> Vec<AnyElement> {
    use super::WithTooltip as _;
    use gpui::InteractiveElement as _;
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
    let mut rows = vec![
        kit::field(
            "Name",
            None,
            None,
            super::h_flex()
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
        let id = ElementId::NamedChild(Arc::new(reroll_id.clone()), part.label().into());
        let value = gpui::SharedString::from(npc.part(part).to_owned());
        let tip_id = ElementId::NamedChild(Arc::new(id.clone()), "full-trait".into());
        rows.push(
            kit::field(
                part.label(),
                None,
                None,
                super::h_flex()
                    .gap(theme::S)
                    .child(
                        div()
                            .id(tip_id)
                            .flex_1()
                            .min_w_0()
                            .max_w(theme::FORM_WIDTH)
                            // A long trait can run past the end of a narrow field.
                            // Hover reads it without moving the caret to scroll.
                            .when(!value.is_empty(), |field| field.with_tooltip(value.clone()))
                            .child(
                                kit::TextField::new(id, value)
                                    .name(format!("NPC {}", part.label().to_lowercase()))
                                    .on_change(on_attribute(at - 1)),
                            ),
                    )
                    .child(reroll(part, at)),
            )
            .into_any_element(),
        );
    }
    rows
}
