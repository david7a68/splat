//! A Library pane's footer: the typed lines (`design::outcome::plain`) drawn by `kit::messages`,
//! in the footer's one order. A press carries its line's ticket, so it reaches only the entry its
//! line showed, and goes to `Library::press_with_roster`.
use crate::gui::{SplatRoot, kit};
use crate::library::LibraryPress;
use crate::library::model::FooterLine;
use gpui::{AnyElement, Context};

/// The Undo scope of the page's right side (the open entry, a form, the empty reader): its
/// results and its controls share it, whichever view it shows (`kit::undo_key`).
pub(super) fn reader_scope() -> kit::UndoScope {
    kit::UndoScope::new("library-reader")
}

pub(super) fn press_line(root: &mut SplatRoot, press: crate::design::outcome::Press<LibraryPress>) {
    let app = &mut root.app;
    app.library
        .press_with_roster(press, &root.ctx, &mut app.campaigns, |id| {
            app.encounters.draft_uses_creature(id)
        });
}

/// The footer's lines as kit messages. Empty with no line.
pub(super) fn render(
    footer: kit::messages::Footer,
    scope: &kit::UndoScope,
    lines: Vec<FooterLine<LibraryPress>>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    render_named(footer, scope, lines, cx)
}

pub(super) fn render_named(
    id: impl Into<kit::messages::Footer>,
    scope: &kit::UndoScope,
    lines: Vec<FooterLine<LibraryPress>>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        id,
        scope,
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            if press.id == LibraryPress::UndoFight {
                super::reader::undo_fight(root, press.ticket);
                cx.notify();
                return;
            }
            press_line(root, press);
            cx.notify();
        }),
    )
}
