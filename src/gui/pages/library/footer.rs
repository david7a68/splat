//! A Library pane's footer
use crate::gui::{SplatRoot, kit};
use crate::library::LibraryPress;
use crate::library::model::FooterLine;
use gpui::{AnyElement, Context};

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
