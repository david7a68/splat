//! The creature that `Make it yours` opened, beside the roster in Add participants' place
//!: `This campaign’s creature` with Done while nothing is
//! changed, the save row (its state word, `Discard creature changes`, `Save creature`), the
//! name, hit points and armour class, and its text as Markdown under a quiet section. A failed
//! Save says why in the pane's footer. While its file changed on disk, the conflict shows here.
use super::common::with_page;
use crate::gui::theme::{Density, S, SCROLL_BAR_WIDTH, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};
use splat_encounters_ui::encounters::CopyTarget;
use splat_encounters_ui::encounters::model::{
    CreatureAct, CreatureField, CreatureView, SaveTarget,
};

fn act(
    cx: &mut Context<SplatRoot>,
    act: CreatureAct,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        with_page(root, |page, _, active, campaigns| {
            page.creature_act(act, active, campaigns.modules())
        });
        cx.notify();
    })
}

fn field(
    cx: &mut Context<SplatRoot>,
    which: CreatureField,
) -> impl Fn(&str, &mut gpui::Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root, words: &str| {
        root.app.encounters.edit_creature(which, words);
    })
}

/// The pane.
pub(super) fn pane(
    root: &SplatRoot,
    view: &CreatureView,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    if let Some(disk) = &view.disk {
        return super::disk::view(
            "creature-disk",
            disk,
            |root: &mut SplatRoot, keep| {
                with_page(root, |page, _, _, _| page.creature_disk_choice(keep));
            },
            cx,
        );
    }
    let mut heading = kit::h_flex()
        .min_h(Density::Read.control())
        .child(div().flex_1().child(kit::text(
            Type::Heading,
            c.text,
            match &view.copy_of {
                Some((from, _)) => format!("Copy of {from}"),
                None if view.new => "New creature".to_owned(),
                None => "This campaign’s creature".to_owned(),
            },
        )));
    if !view.dirty {
        heading = heading.child(
            kit::Button::quiet("creature-done", "Done")
                .name("Done with this creature")
                .density(Density::Read)
                .on_click(act(cx, CreatureAct::Close)),
        );
    }
    let heading = kit::v_flex()
        .child(heading)
        .children(
            view.new
                .then(|| {
                    let target = root.app.encounters.add_destination().unwrap_or_else(|| "the roster".to_owned());
                    kit::help(format!("Save creature adds it to {target}."))
                }),
        )
        .children(view.copy_of.as_ref().map(|(from, target)| match target {
            CopyTarget::Row(_) => kit::help(format!(
                "Save creature replaces {from} in the row marked “Copy goes here”. Closing leaves no copy."
            )).min_h(Type::Small.line_px() * 2.0 + XS + Density::Read.control()),
            CopyTarget::NewRow => kit::help("Save creature adds the copy to the roster as a new enemy.").min_h(Type::Small.line_px() * 2.0 + XS + Density::Read.control()),
            CopyTarget::Choose => kit::v_flex()
                .gap(XS)
                .child(kit::help("The original row is unavailable. Restore it or use a new row for this copy."))
                .child(kit::h_flex().child(
                    kit::Button::secondary("creature-new-row", "Use a new row")
                        .density(Density::Read)
                        .on_click(act(cx, CreatureAct::UseNewRow)),
                )),
        }));
    // The save row by its one rule: the word and Discard at the left, Save creature at the right.
    let (icon, word, color) = &view.state;
    let mut state = kit::h_flex().gap(XS).child(kit::status(&kit::Status::new(
        icon.clone(),
        word.clone(),
        crate::gui::theme::color(*color),
    )));
    if view.discard {
        state = state.child(
            kit::Button::quiet("creature-discard", "Discard")
                .name("Discard creature changes")
                .density(Density::Read)
                .on_click(act(cx, CreatureAct::Close)),
        );
    }
    // Keep Save at the Name field's right edge, on its own line if necessary.
    let save = super::common::save_button(root, SaveTarget::Creature, view.save_primary)
        .blocked(view.save_blocked.clone())
        .on_click(act(cx, CreatureAct::Save));
    let save_row = kit::wrapping_row()
        .pr(SCROLL_BAR_WIDTH)
        .gap(XS)
        .min_h(Density::Read.control())
        .child(state)
        .child(div().ml_auto().child(save));
    let key = view.path.clone();
    let fields = kit::v_flex()
        .gap(XS)
        .child(kit::field(
            "Name",
            None,
            None,
            kit::TextField::new(
                ElementId::Name(format!("creature-name:{key}").into()),
                view.name.clone(),
            )
            .name("Name")
            .placeholder("Name")
            .focus_selected(view.focus_name)
            .on_change(field(cx, CreatureField::Name)),
        ))
        .children(
            view.name_warning
                .clone()
                .map(|words| kit::Message::new(kit::Tone::Warning, words)),
        )
        .child(
            kit::flex_row()
                .gap(S)
                .child(kit::field(
                    "Hit points",
                    None,
                    None,
                    kit::TextField::new(
                        ElementId::Name(format!("creature-hp:{key}").into()),
                        view.hp.clone(),
                    )
                    .name("Hit points")
                    .placeholder("HP")
                    .width(px(56.0))
                    .focus_selected(view.focus_hp)
                    .on_change(field(cx, CreatureField::Hp)),
                ))
                .child(kit::field(
                    "Armor class",
                    None,
                    None,
                    kit::TextField::new(
                        ElementId::Name(format!("creature-ac:{key}").into()),
                        view.armor_class.clone(),
                    )
                    .name("Armor class")
                    .placeholder("AC")
                    .width(px(56.0))
                    .on_change(field(cx, CreatureField::ArmorClass)),
                ))
                .child(kit::field(
                    "Initiative",
                    None,
                    None,
                    kit::TextField::new(
                        ElementId::Name(format!("creature-initiative:{key}").into()),
                        view.initiative.clone(),
                    )
                    .name("Initiative bonus")
                    .placeholder("+0")
                    .width(px(56.0))
                    .on_change(field(cx, CreatureField::Initiative)),
                ))
                .child(kit::field(
                    "CR",
                    None,
                    None,
                    kit::TextField::new(
                        ElementId::Name(format!("creature-cr:{key}").into()),
                        view.cr.clone(),
                    )
                    .name("Challenge rating")
                    .placeholder("CR")
                    .width(px(56.0))
                    .focus_selected(view.focus_cr)
                    .on_change(field(cx, CreatureField::Cr)),
                )),
        )
        .child(
            kit::QuietSection::new(
                ElementId::Name(format!("creature-text-section:{key}").into()),
                "Its text, as Markdown",
            )
            .child(
                kit::TextEditor::new(
                    ElementId::Name(format!("creature-text:{key}").into()),
                    view.body.clone(),
                )
                .name("Creature text")
                .mono()
                .rows(12)
                .follow_links(None)
                .on_change(field(cx, CreatureField::Body)),
            ),
        );
    let mut pane = kit::Pane::new(ElementId::Name(format!("creature-pane:{key}").into()))
        .flush()
        .child(fields);
    if let Some(error) = &view.error {
        pane = pane.footer(kit::Message::new(kit::Tone::Error, error.clone()));
    }
    kit::v_flex()
        .key_context(super::super::save::scope(super::CREATURE))
        .size_full()
        .gap(XS)
        .child(heading)
        .child(save_row)
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}
