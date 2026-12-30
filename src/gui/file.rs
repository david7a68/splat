//! File links from every page report to the window that opened them.
use super::{SplatRoot, icons, kit, theme};
use crate::world::texts::ExternalEdit;
use gpui::{Context, IntoElement, ParentElement};
use kit::{IconButton, Message, OpenFile, Tone};
use splat_campaign::file_batch::NoteDeletion;
use uuid::Uuid;

type Delete = Box<dyn FnOnce(&mut SplatRoot, &NoteDeletion)>;

/// A confirmation is good for one attempt on the original file only.
pub(super) struct PendingDelete {
    plan: NoteDeletion,
    campaign: Option<Uuid>,
    execute: Delete,
}

/// The last file link that needs the DM: it failed, or its note has an unsaved edit here.
pub(crate) struct Warning {
    file: OpenFile,
    issue: Result<ExternalEdit, String>,
}

impl Warning {
    fn words(&self, app: &crate::Splat) -> Option<String> {
        match &self.issue {
            Ok(edit) => edit.words(&app.world_notes, self.file.path()),
            Err(words) => Some(words.clone()),
        }
    }
}

impl SplatRoot {
    pub(crate) fn delete_note(
        &mut self,
        plan: NoteDeletion,
        execute: impl FnOnce(&mut Self, &NoteDeletion) + 'static,
    ) {
        if !plan.permanent() {
            return execute(self, &plan);
        }
        self.deleting_note = Some(PendingDelete {
            plan,
            campaign: self.app.campaigns.active_id(),
            execute: Box::new(execute),
        });
    }

    pub(super) fn delete_dialog(
        &mut self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let ask = self.deleting_note.as_ref()?;
        if ask.campaign != self.app.campaigns.active_id() {
            self.deleting_note = None;
            return None;
        }
        let path = ask.plan.path().display().to_string();
        let keep = |root: &mut Self| root.deleting_note = None;
        let confirm = |root: &mut Self| {
            if let Some(ask) = root.deleting_note.take()
                && ask.campaign == root.app.campaigns.active_id()
            {
                (ask.execute)(root, &ask.plan.confirmed());
            }
        };
        let dialog = kit::Dialog::new("note-delete", "Delete this file for good?")
            .child(kit::text::path_line(theme::Type::Body, theme::colors().text, path))
            .child(kit::body_text("This disk has no Trash. You can undo the deletion only while this campaign stays open."))
            .action(kit::Button::secondary("note-delete-keep", "Keep the file")
                .on_click(kit::clicked(cx, keep)))
            .action(kit::Button::destructive("note-delete-confirm", "Delete for good")
                .on_click(kit::clicked(cx, confirm)))
            .on_escape(kit::on_act(cx, keep));
        Some(dialog.present(window, cx))
    }

    pub(crate) fn has_draft_warning(&self, campaign: Uuid, note: Uuid) -> bool {
        self.file_warning.as_ref().is_some_and(|warning| {
            matches!(&warning.issue, Ok(edit) if edit.owner() == (campaign, note))
                && warning.words(&self.app).is_some()
        })
    }

    pub(crate) fn open_file(&mut self, file: &OpenFile, cx: &mut Context<Self>) {
        let issue = match file.url() {
            Ok(url) => {
                // The note's unsaved words go to the file before another editor opens it.
                let unsaved = match file {
                    OpenFile::Edit(path) => self.app.world_notes.prepare_external_edit(path),
                    OpenFile::Show(_) | OpenFile::Folder(_) => None,
                };
                #[cfg(not(test))]
                cx.open_url(&url);
                #[cfg(test)]
                self.opened_files.push(url);
                unsaved.map(Ok)
            }
            Err(words) => {
                // A Timeline copy that is gone also ends its question.
                self.app.timeline.missing_copy(file.path());
                Some(Err(words))
            }
        };
        let draft = |warning: &Warning| warning.issue.is_ok();
        if issue.is_some() || !self.file_warning.as_ref().is_some_and(draft) {
            let file = file.clone();
            self.file_warning = issue.map(|issue| Warning { file, issue });
        }
        cx.notify();
    }

    pub(crate) fn file_notice(&mut self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let warning = self.file_warning.as_ref()?;
        let Some(words) = warning.words(&self.app) else {
            self.file_warning = None;
            return None;
        };
        let path = warning.file.path().display().to_string();
        let line = kit::text::path_line(theme::Type::Small, theme::colors().muted, path);
        let close = IconButton::new("file-warning-close", icons::CLOSE, "Dismiss file warning")
            .on_click(kit::clicked(cx, |root| root.file_warning = None));
        let mut message = Message::new(Tone::Warning, words)
            .detail(line)
            .dismiss(close);
        if let Ok(edit) = &warning.issue
            && edit.can_retry(&self.app.world_notes)
        {
            let (campaign, note) = edit.owner();
            message = message.action(Self::retry_text("file-retry", campaign, note, cx));
        }
        Some(kit::status::page_notice().child(message))
    }

    pub(crate) fn retry_text(
        control: impl Into<gpui::ElementId>,
        campaign: Uuid,
        note: Uuid,
        cx: &Context<Self>,
    ) -> kit::Button {
        kit::Button::secondary(control, "Retry save")
            .key("Ctrl+S in text")
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_notes.save_now(campaign, note)
            }))
    }
}
