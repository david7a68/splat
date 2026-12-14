//! A pane's footer messages (`design::outcome::Messages` in a `PaneFrame`): every result
//! with its Undo, then the reasons, then the notices, from the stores' own lines
//! (`design::outcome::plain`), drawn by `kit::messages`. Each control's press carries its store's
//! ticket, so an Undo acts only on the result its line showed; a replaced result's press does
//! nothing.
use super::{SplatRoot, world};
use crate::design::outcome::Press;
use crate::design::outcome::plain::PlainLine;
use crate::gui::kit;
use crate::world::FooterAct;
use gpui::{AnyElement, Context};

/// A footer press, as the page takes it: its own result and ticks, the trackers' Undo, the
/// reader's results; then what the view does beside (copy, open).
pub(super) fn pressed(root: &mut SplatRoot, press: Press<FooterAct>, cx: &mut Context<SplatRoot>) {
    if let FooterAct::UndoCreation(id) = press.id {
        root.undo_creation(id, press.ticket, cx);
        return;
    }
    let Some((campaign, index)) = world(root) else {
        return;
    };
    let app = &mut root.app;
    if matches!(press.id, FooterAct::UndoDelete | FooterAct::DeletedPage(_)) {
        if let Some(ticket) = press.ticket {
            app.world_page
                .files
                .press(press.id, ticket, index, &root.ctx);
            cx.notify();
        }
        return;
    }
    if press.id == FooterAct::UndoThread {
        if let (Some(id), Some(ticket)) = (app.world_page.selected(), press.ticket) {
            app.sessions.undo_thread(id, ticket);
            app.world_page
                .reload
                .add(crate::lookup::Changed::Everything);
            cx.notify();
        }
        return;
    }
    let effect = app.world_page.footer_press_plain(
        press,
        &index,
        &campaign,
        &mut crate::trackers::Reader(&mut app.trackers),
    );
    root.reader_effect(effect, cx);
}

impl SplatRoot {
    pub(crate) fn undo_creation(
        &mut self,
        id: uuid::Uuid,
        ticket: Option<crate::design::results::Ticket>,
        cx: &mut Context<Self>,
    ) {
        if let (Some(ticket), Some(index)) = (ticket, self.app.lookup.index()) {
            let page = &mut self.app.world_page;
            page.creations.press(id, ticket, &index, &self.ctx);
            cx.notify();
        }
    }

    /// Recheck the drafts in this window after the disk check answers.
    pub(in crate::gui::pages) fn follow_creation_undo(&mut self) {
        let app = &mut self.app;
        if !app.world_page.creations.checking() && !app.world_page.files.checking() {
            return;
        }
        let open = app.campaigns.active_campaign();
        app.world_page
            .follow_creation_undo(open.as_ref(), &mut app.lookup, |target| {
                open.as_ref().is_some_and(|campaign| {
                    self.pages
                        .world
                        .thread_protects(campaign, &mut app.sessions, target)
                        || app
                            .sessions
                            .draft_links_to(&campaign.path, &app.timeline, target)
                        || app.encounters.draft_links_to(target)
                        || (app.library.dirty()
                            && app.library.open_file().is_some_and(|file| {
                                let path = crate::world::indexed_path(&campaign.path, &file);
                                target.source(&path, app.library.draft_text())
                            }))
                })
            });
    }

    /// World and Lookup share the same reader and the same file and clipboard actions.
    pub(crate) fn reader_effect(
        &mut self,
        effect: Option<crate::world::model::Effect>,
        cx: &mut Context<Self>,
    ) {
        match effect {
            Some(crate::world::model::Effect::Copy(words)) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
            }
            Some(crate::world::model::Effect::Edit(path)) => {
                self.open_file(&kit::OpenFile::Edit(path), cx)
            }
            None => {}
        }
        cx.notify();
    }
}

/// The lines as kit messages.
pub(super) fn render(
    lines: Vec<PlainLine<FooterAct>>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        "world-footer",
        &super::detail_scope(),
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            self::pressed(root, press, cx);
        }),
    )
}
