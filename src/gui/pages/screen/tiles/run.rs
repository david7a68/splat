//! The open fight: its sides, whose turn it is, and who is down.
use super::super::tile::{self, Body, Room, View};
use crate::design::{HpState, hp_state};
use crate::gui::theme::{MIN_TARGET, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled,
};

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let key = &room.key;
    let id = |part: &str| ElementId::Name(format!("screen-{}-{part}", key.element_name()).into());
    let Some(run) = root.app.encounters.run() else {
        let open = (!room.arranging).then(|| {
            let open = tile::on(key, cx, |root, _, _, cx| {
                root.show_page(crate::Page::Encounters, cx);
            });
            let link = kit::Link::new(id("encounters"), "Open Encounters");
            link.on_click(open).into_any_element()
        });
        return View::empty(crate::NO_FIGHT_OPEN, open);
    };
    let line = |ty, words| kit::text::one_line(ty, colors().text, words);
    let sides = crate::screen::fight::of_run(run);
    let sides = sides.into_iter().map(|side| line(Type::Small, side));
    let mut column = kit::v_flex().gap(XS).w_full().children(sides);
    let strip = run.strip();
    if !strip.running {
        let words = format!("{} · {}", run.state_words(false), strip.name);
        column = column.child(line(Type::Strong, words));
    } else {
        column = column.children(run.turn_reminders().map(|reminders| {
            if room.arranging {
                return line(Type::Strong, reminders.0).into_any_element();
            }
            let width = room.content_width();
            let words =
                crate::gui::pages::run::turn_reminder(id("reminders"), reminders, width, window);
            gpui::div()
                .id("fight-reminder")
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(kit::layer::in_window(words))
                .into_any_element()
        }));
        for (state, label) in [(HpState::Zero, "At 0 HP"), (HpState::Bloodied, "Bloodied")] {
            let all = run.state().participants.iter().filter(|one| one.present);
            let hurt = all.filter(|one| hp_state(one.hp(), one.max_hp) == state);
            let names: Vec<_> = hurt.map(|one| one.shown_name()).collect();
            if !names.is_empty() {
                column = column.child(kit::body_text(format!("{label}: {}", names.join(", "))));
            }
        }
    }
    if room.arranging {
        return View::body(Body::Content(column.into_any_element()));
    }
    let open = || {
        tile::on(key, cx, |root, _: &gpui::ClickEvent, _, cx| {
            root.show_page(crate::Page::Run, cx);
        })
    };
    let back = crate::gui::pages::run::back_label(run);
    let button = kit::IconButton::new(id("open-fight"), icons::OPEN_OUT, back)
        .hint(format!("{back} (Enter)"))
        .on_click(open());
    let summary = column
        .id(id("fight-summary"))
        .min_h(MIN_TARGET)
        .cursor_pointer();
    let summary = summary.on_click(open());
    View {
        actions: vec![button.into_any_element()],
        ..View::body(Body::Content(summary.into_any_element()))
    }
}
