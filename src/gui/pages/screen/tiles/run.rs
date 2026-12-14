//! The run tile, `Fight`: each side with its count and HP states first, then the round and
//! current turn, then reminders or the next name. It reads the run and changes nothing.
//! Enter, or a press on `Back to fight` (an icon
//! button at the title line's end, so the body fits the kind's default span), shows the Run page.
//! With no fight open: `No fight open`.
use super::super::tile::{Body, Room, View};
use crate::gui::theme::{Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{Context, ElementId, IntoElement, ParentElement, Styled};

/// The tile.
pub(super) fn view(root: &mut SplatRoot, room: &Room, cx: &mut Context<SplatRoot>) -> View {
    let c = colors();
    let Some(run) = root.app.encounters.run() else {
        return View::body(Body::Empty {
            words: crate::NO_FIGHT_OPEN.into(),
            action: None,
        });
    };
    let strip = run.strip();
    let mut column = kit::v_flex().gap(XS).w_full();
    for side in crate::screen::fight::of_run(run) {
        column = column.child(kit::text::one_line(Type::Small, c.text, side));
    }
    if strip.running {
        column = column.child(kit::text::one_line(
            Type::Name,
            c.turn.current,
            format!(
                "Round {} · {}",
                strip.round,
                strip.current.as_deref().unwrap_or("?")
            ),
        ));
        if let Some((words, _, full)) = run.turn_reminders() {
            column = column.child(crate::gui::pages::run::turn_reminder(
                ElementId::Name(
                    format!(
                        "screen-{}-{}-reminders",
                        room.key.grid().0,
                        room.key.tile().0
                    )
                    .into(),
                ),
                words,
                full,
            ));
        } else if let Some(next) = &strip.next {
            column = column.child(kit::text::one_line(
                Type::Small,
                c.muted,
                format!("Next: {next}"),
            ));
        }
    } else {
        column = column.child(kit::text::one_line(
            Type::Strong,
            c.text,
            format!("{} · {}", run.state_words(false), strip.name),
        ));
    }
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
        "Back to fight",
    )
    .hint("Back to fight (Enter)")
    .on_click(super::super::tile::on(
        root,
        &room.key,
        cx,
        |root, _, _, cx| root.show_page(crate::Page::Run, cx),
    ));
    View {
        actions: vec![open.into_any_element()],
        warning: None,
        body: Body::Content(column.into_any_element()),
    }
}

/// Enter on the tile shows the Run page while a fight is open.
pub(super) fn key(root: &mut SplatRoot, key: &str, own: bool, cx: &mut Context<SplatRoot>) -> bool {
    if key == "enter" && own && root.app.encounters.has_run() {
        root.show_page(crate::Page::Run, cx);
        return true;
    }
    false
}
