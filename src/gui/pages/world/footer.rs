//! A pane's footer messages (`design::outcome::Messages` in a `PaneFrame`): every result
//! with its Undo, then the reasons, then the notices, from the stores' own lines
//! (`design::outcome::plain`), drawn by `kit::messages`. Each control's press carries its store's
//! ticket, so an Undo acts only on the result its line showed; a replaced result's press does
//! nothing.
use super::{SplatRoot, reader::Host, world};
use crate::design::outcome::Press;
use crate::design::outcome::plain::PlainLine;
use crate::gui::kit;
use crate::world::FooterAct;
use gpui::{AnyElement, Context, Window};

/// A receipt belongs to one reader, campaign and choice. A later Rename gets a new ticket.
pub(super) type CopyOwner = (uuid::Uuid, FooterAct, Option<crate::design::ResultOrder>);

impl Host {
    pub(crate) fn receipts(
        self,
        root: &mut SplatRoot,
        mut lines: Vec<PlainLine<FooterAct>>,
    ) -> Vec<PlainLine<FooterAct>> {
        let Some(campaign) = root.app.campaigns.active_id() else {
            return lines;
        };
        let receipt = self.jump(root).copied.as_ref().and_then(kit::Copied::owner);
        for line in &mut lines {
            for at in 0..line.choices.len() {
                let Some(press) = line.press_choice(at) else {
                    continue;
                };
                if matches!(
                    press.id,
                    FooterAct::GoneCopy(_)
                        | FooterAct::LostCopy(_)
                        | FooterAct::TextCopy(_)
                        | FooterAct::CopyKeptLinks
                        | FooterAct::CopyLinkingFiles(_)
                ) {
                    let copied = receipt == Some(&(campaign, press.id, line.ticket_order()));
                    line.choices[at].form =
                        crate::design::outcome::plain::ChoiceForm::Copy { copied };
                }
            }
        }
        lines
    }
}

/// A footer press, as the page takes it: its own result and ticks, the trackers' Undo, the
/// reader's results; then what the view does beside (copy, open).
pub(super) fn pressed(
    root: &mut SplatRoot,
    press: Press<FooterAct>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if press.id == FooterAct::UndoLinks {
        root.undo_links(Host::World, press.ticket, cx);
        return;
    }
    if let FooterAct::UndoCreation(id) = press.id {
        root.undo_creation(id, press.ticket, cx);
        return;
    }
    let Some((campaign, index)) = world(root) else {
        return;
    };
    let owner = (campaign.id, press.id.clone(), press.ticket_order());
    let app = &mut root.app;
    if press.id == FooterAct::UndoNameDraft {
        let page = &mut app.world_page;
        if let Some(ticket) = press.ticket
            && let Some(id) = page
                .files
                .undo_name(ticket, &index, app.world_notes.texts())
        {
            page.press_note(id);
            root.pages.world.focus_rename = true;
            cx.notify();
        }
        return;
    }
    if matches!(press.id, FooterAct::UndoDelete | FooterAct::DeletedPage(_)) {
        if let Some(ticket) = press.ticket {
            app.world_page
                .files
                .press(press.id, ticket, index, &root.ctx);
            cx.notify();
        }
        return;
    }
    if press.id == FooterAct::UndoAnswerDraft {
        root.pages.world.focus_answer = true;
    }
    if press.id == FooterAct::UndoThreadDraft {
        if let (Some(id), Some(ticket)) = (app.world_page.selected(), press.ticket) {
            root.pages
                .world
                .threads
                .undo_discard(campaign.id, id, ticket);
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
        &app.lookup.reader,
    );
    root.reader_effect(Host::World, owner, effect, window, cx);
}

impl SplatRoot {
    pub(crate) fn undo_links(
        &mut self,
        host: Host,
        ticket: Option<crate::design::results::Ticket>,
        cx: &mut Context<Self>,
    ) {
        if let (Some(ticket), Some(index)) = (ticket, self.app.lookup.index()) {
            let page = &mut self.app.world_page;
            let reader = match host {
                Host::World => &page.reader,
                Host::Lookup => &self.app.lookup.reader,
            };
            page.creations.press_links(reader, ticket, index, &self.ctx);
            cx.notify();
        }
    }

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
        let deleted =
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
        if let Some(id) = deleted {
            super::list::after_delete(self, id);
        } else if app.world_page.files.form().is_some() && !app.world_page.files.checking() {
            self.pages.world.focus_rename = true;
        }
    }

    /// World and Lookup share the same reader and the same file and clipboard actions.
    pub(crate) fn reader_effect(
        &mut self,
        host: Host,
        owner: CopyOwner,
        effect: Option<crate::world::model::Effect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match effect {
            Some(crate::world::model::Effect::Copy(words)) => {
                host.jump(self).copied = Some(kit::Copied::write(owner, words, window, cx));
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
    root: &mut SplatRoot,
    id: impl Into<kit::messages::Footer>,
    lines: Vec<PlainLine<FooterAct>>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        id,
        &super::detail_scope(),
        Host::World.receipts(root, lines),
        kit::messages::handler(cx, pressed),
    )
}
