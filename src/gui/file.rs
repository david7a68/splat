//! File links from every page report to the window that opened them.
use super::{SplatRoot, icons, kit, theme};
use crate::world::texts::ExternalEdit;
use gpui::{Context, IntoElement, ParentElement};
use kit::{IconButton, Message, OpenFile, Tone};
use splat_campaign::file_batch::NoteDeletion;
use splat_encounters_ui::encounters::PendingSave;
use std::rc::Rc;
use uuid::Uuid;

type Delete = Box<dyn FnOnce(&mut SplatRoot, Option<&NoteDeletion>)>;

/// A confirmation is good for one attempt on the original file only.
pub(super) struct PendingDelete {
    plan: Rc<NoteDeletion>,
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
        self.ask_delete(
            plan,
            Box::new(move |root, confirmed| {
                if let Some(plan) = confirmed {
                    execute(root, plan);
                }
            }),
        );
    }

    fn ask_delete(&mut self, plan: NoteDeletion, execute: Delete) {
        self.deleting_note = Some(PendingDelete {
            plan: Rc::new(plan),
            campaign: self.app.campaigns.active_id(),
            execute,
        });
    }

    /// A save can have several questions. Never write between two answers.
    pub(crate) fn ask_groups(
        &mut self,
        mut save: PendingSave,
        finish: impl FnOnce(&mut Self, PendingSave) + 'static,
    ) {
        let Some(plan) = save.question().cloned() else {
            return finish(self, save);
        };
        self.ask_delete(
            plan,
            Box::new(move |root, confirmed| {
                if let Some(plan) = confirmed {
                    save.confirm(plan);
                    root.ask_groups(save, finish);
                } else {
                    root.app.encounters.finish_group_save(save);
                }
            }),
        );
    }

    pub(super) fn delete_dialog(
        &mut self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.deleting_note.is_none()
            && let Some(save) = self.app.encounters.take_group_save()
        {
            self.ask_groups(save, |root, save| {
                root.app.encounters.finish_group_save(save)
            });
        }
        let ask = self.deleting_note.as_ref()?;
        if ask.campaign != self.app.campaigns.active_id() {
            self.deleting_note = None;
            return None;
        }
        let path = ask.plan.path().display().to_string();
        // A second question in the same save must also focus Keep.
        let id = gpui::ElementId::Name(format!("note-delete:{path}").into());
        let answer = |delete: bool| {
            let shown = Rc::clone(&ask.plan);
            move |root: &mut Self| {
                // A late press on the first question cannot answer the next.
                if let Some(ask) = root
                    .deleting_note
                    .take_if(|ask| Rc::ptr_eq(&ask.plan, &shown))
                    && ask.campaign == root.app.campaigns.active_id()
                {
                    let plan = delete.then(|| ask.plan.as_ref().clone().confirmed());
                    (ask.execute)(root, plan.as_ref());
                }
            }
        };
        let dialog = kit::Dialog::new(id, "Delete this file for good?")
            .child(kit::text::path_line(theme::Type::Body, theme::colors().text, path))
            .child(kit::body_text("This disk has no Trash. You can undo the deletion only while this campaign stays open."))
            .action(kit::Button::secondary("note-delete-keep", "Keep the file")
                .on_click(kit::clicked(cx, answer(false))))
            .action(kit::Button::destructive("note-delete-confirm", "Delete for good")
                .on_click(kit::once(kit::clicked(cx, answer(true)))))
            .on_escape(kit::on_act(cx, answer(false)));
        Some(dialog.present(window, cx))
    }

    pub(crate) fn has_draft_warning(&self, campaign: Uuid, note: Uuid) -> bool {
        self.file_warning.as_ref().is_some_and(|warning| {
            matches!(&warning.issue, Ok(edit) if edit.owner() == (campaign, note))
                && warning.words(&self.app).is_some()
        })
    }

    pub(crate) fn open_file(&mut self, file: &OpenFile, cx: &mut Context<Self>) {
        if let OpenFile::Earlier(path) = file {
            super::pages::settings::earlier::open_file(self, path);
            return cx.notify();
        }
        let issue = match file.url() {
            Ok(url) => {
                // The note's unsaved words go to the file before another editor opens it.
                let unsaved = match file {
                    OpenFile::Edit(path) => self.app.world_notes.prepare_external_edit(path),
                    OpenFile::Show(_) | OpenFile::Folder(_) | OpenFile::Earlier(_) => None,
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
