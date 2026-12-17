//! The fight strip holds initiative. The Fight tile names the sides and the
//! creatures who need attention. A press on the summary returns to the run.
use super::super::tile::{Body, Room, View};
use crate::gui::theme::{Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled,
};

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let c = colors();
    let Some(run) = root.app.encounters.run() else {
        return View::body(Body::Empty {
            words: crate::NO_FIGHT_OPEN.into(),
            action: (!room.arranging).then(|| {
                kit::Link::new(
                    format!("screen-{}-encounters", room.key.element_name()),
                    "Open Encounters",
                )
                .on_click(super::super::tile::on(
                    root,
                    &room.key,
                    cx,
                    |root, _, _, cx| {
                        root.show_page(crate::Page::Encounters, cx);
                    },
                ))
                .into_any_element()
            }),
        });
    };
    let strip = run.strip();
    let mut column = kit::v_flex().gap(XS).w_full();
    for side in crate::screen::fight::of_run(run) {
        column = column.child(kit::text::one_line(Type::Small, c.text, side));
    }
    if strip.running {
        if let Some(reminders) = run.turn_reminders() {
            if room.arranging {
                column = column.child(kit::text::one_line(Type::Strong, c.text, reminders.0));
            } else {
                column = column.child(
                    gpui::div()
                        .id("fight-reminder")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        // The turn belongs to the window. A short tile cannot fit its list.
                        .child(kit::layer::in_window(
                            crate::gui::pages::run::turn_reminder(
                                ElementId::Name(
                                    format!(
                                        "screen-{}-{}-reminders",
                                        room.key.grid().0,
                                        room.key.tile().0
                                    )
                                    .into(),
                                ),
                                reminders,
                                room.content_width(),
                                window,
                            ),
                        )),
                );
            }
        }
        use crate::design::{HpState, hp_state};
        for (state, label) in [(HpState::Zero, "At 0 HP"), (HpState::Bloodied, "Bloodied")] {
            let names = run
                .state()
                .participants
                .iter()
                .filter(|p| p.present && hp_state(p.hp(), p.max_hp) == state)
                .map(|p| p.shown_name())
                .collect::<Vec<_>>();
            if !names.is_empty() {
                column = column.child(kit::body_text(format!("{label}: {}", names.join(", "))));
            }
        }
    } else {
        column = column.child(kit::text::one_line(
            Type::Strong,
            c.text,
            format!("{} · {}", run.state_words(false), strip.name),
        ));
    }
    if room.arranging {
        return View::body(Body::Content(column.into_any_element()));
    }
    let summary = column
        .id(ElementId::Name(
            format!("screen-{}-fight-summary", room.key.element_name()).into(),
        ))
        .min_h(crate::gui::theme::MIN_TARGET)
        .cursor_pointer()
        .on_click(super::super::tile::on(
            root,
            &room.key,
            cx,
            |root, _, _, cx| {
                root.show_page(crate::Page::Run, cx);
            },
        ));
    let back = crate::gui::pages::run::back_label(run);
    let open = kit::IconButton::new(
        ElementId::Name(
            format!(
                "screen-{}-{}-open-fight",
                room.key.grid().0,
                room.key.tile().0
            )
            .into(),
        ),
        icons::OPEN_OUT,
        back,
    )
    .hint(format!("{back} (Enter)"))
    .on_click(super::super::tile::on(
        root,
        &room.key,
        cx,
        |root, _, _, cx| root.show_page(crate::Page::Run, cx),
    ));
    View {
        actions: vec![open.into_any_element()],
        warning: None,
        body: Body::Content(summary.into_any_element()),
    }
}

/// Enter on the tile shows the Run page while a fight is open.
pub(super) fn key(root: &mut SplatRoot, key: &str, own: bool, cx: &mut Context<SplatRoot>) -> bool {
    if key == "enter" && own {
        let page = if root.app.encounters.has_run() {
            crate::Page::Run
        } else {
            crate::Page::Encounters
        };
        root.show_page(page, cx);
        return true;
    }
    false
}
