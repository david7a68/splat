//! File links from every page report to the window that opened them.
use super::{SplatRoot, icons, kit, theme};
use gpui::{Context, InteractiveElement, IntoElement, ParentElement};
use kit::{IconButton, Message, OpenFile, Tone, WithTooltip};

/// The last file link that failed in this window. Dropping the warning cancels its check.
pub(crate) struct Warning {
    file: OpenFile,
    issue: Issue,
}

enum Issue {
    Link {
        words: String,
        missing_copy: bool,
        _watch: gpui::Task<()>,
    },
    Draft(crate::world::texts::ExternalEdit),
}

impl SplatRoot {
    pub(crate) fn has_draft_warning(&self, campaign: uuid::Uuid, note: uuid::Uuid) -> bool {
        self.file_warning.as_ref().is_some_and(|warning| {
            matches!(&warning.issue, Issue::Draft(edit) if edit.owner() == (campaign, note)
                && edit.words(self.app.world_notes.texts(), warning.file.path()).is_some())
        })
    }

    pub(crate) fn open_file(&mut self, file: &OpenFile, cx: &mut Context<Self>) {
        let issue = match file.url() {
            Ok(url) => {
                let draft = match file {
                    OpenFile::Edit(path) => {
                        self.app.world_notes.texts().prepare_external_edit(path)
                    }
                    OpenFile::Show(_) => None,
                };
                if self.file_warning.as_ref().is_some_and(|w| {
                    matches!(w.issue, Issue::Link { .. }) && w.file.path() == file.path()
                }) {
                    self.file_warning = None;
                }
                #[cfg(not(test))]
                cx.open_url(&url);
                #[cfg(test)]
                self.opened_files.push(url);
                draft.map(Issue::Draft)
            }
            Err(words) => {
                let missing_copy = self.app.timeline.missing_copy(file.path());
                let words = if missing_copy {
                    let name = file
                        .path()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    format!("{name} is gone. Nothing to compare.")
                } else {
                    words
                };
                // Only a failed link needs a timer. Draft changes already redraw the window.
                let watch = cx.spawn(async move |root, cx| {
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(1))
                            .await;
                        if root.update(cx, Self::check_warning).is_err() {
                            break;
                        }
                    }
                });
                Some(Issue::Link {
                    words,
                    missing_copy,
                    _watch: watch,
                })
            }
        };
        if let Some(issue) = issue {
            self.file_warning = Some(Warning {
                file: file.clone(),
                issue,
            });
        }
        cx.notify();
    }

    fn check_warning(&mut self, cx: &mut Context<Self>) {
        let Some(warning) = &mut self.file_warning else {
            return;
        };
        let Issue::Link {
            words,
            missing_copy,
            ..
        } = &mut warning.issue
        else {
            return;
        };
        match warning.file.url() {
            Ok(_) => self.file_warning = None,
            Err(_) if *missing_copy && matches!(warning.file.path().try_exists(), Ok(false)) => {
                return;
            }
            Err(reason) if reason == *words => return,
            Err(reason) => *words = reason,
        }
        cx.notify();
    }

    /// Saving can switch campaigns, return to the plan or start a fight. The window
    /// shows these warnings even when the editor that made the write has closed.
    pub(crate) fn save_notices(
        &self,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = gpui::Div> + use<> {
        let notice = |words: Option<&str>, name: &'static str, dismiss: fn(&mut Self)| {
            let words = words?;
            let close =
                IconButton::new(name, icons::CLOSE, name).on_click(kit::clicked(cx, dismiss));
            Some(
                kit::status::page_notice()
                    .child(Message::new(Tone::Warning, words.to_owned()).dismiss(close)),
            )
        };
        [
            notice(
                self.app.world_notes.texts().write_warning().as_deref(),
                "Dismiss World save warning",
                |root| root.app.world_notes.texts().dismiss_write_warning(),
            ),
            self.app.campaigns.settings_warning().map(|words| {
                let close = "Dismiss settings save warning";
                kit::status::page_notice().child(
                    Message::new(Tone::Warning, words.to_owned())
                        .action(
                            kit::Button::secondary("retry-settings-save", "Retry save").on_click(
                                kit::clicked(cx, |root| root.app.campaigns.retry_settings_save()),
                            ),
                        )
                        .dismiss(IconButton::new(close, icons::CLOSE, close).on_click(
                            kit::clicked(cx, |root| root.app.campaigns.dismiss_settings_warning()),
                        )),
                )
            }),
            notice(
                self.app.encounters.write_warning.as_deref(),
                "Dismiss encounter save warning",
                |root| {
                    root.app.encounters.write_warning = None;
                },
            ),
        ]
        .into_iter()
        .flatten()
    }

    pub(crate) fn file_notice(&mut self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let warning = self.file_warning.as_ref()?;
        let words = match &warning.issue {
            Issue::Link { words, .. } => words.clone(),
            Issue::Draft(edit) => {
                let Some(words) = edit.words(self.app.world_notes.texts(), warning.file.path())
                else {
                    self.file_warning = None;
                    return None;
                };
                words
            }
        };
        let path = warning.file.path().display().to_string();
        let line = kit::text::path_line(theme::Type::Small, theme::colors().muted, path.clone())
            .id("file-warning-path")
            .with_tooltip(path);
        let close = IconButton::new("file-warning-close", icons::CLOSE, "Dismiss file warning")
            .on_click(kit::clicked(cx, |root| root.file_warning = None));
        let mut message = Message::new(Tone::Warning, words)
            .detail(line)
            .dismiss(close);
        if let Issue::Draft(edit) = &warning.issue
            && edit.can_retry(self.app.world_notes.texts())
        {
            let (campaign, note) = edit.owner();
            message = message.action(Self::retry_text("file-retry", campaign, note, cx));
        }
        Some(kit::status::page_notice().child(message))
    }

    pub(crate) fn retry_text(
        control: impl Into<gpui::ElementId>,
        campaign: uuid::Uuid,
        note: uuid::Uuid,
        cx: &Context<Self>,
    ) -> kit::Button {
        kit::Button::secondary(control, "Retry save")
            .key("Ctrl+S in text")
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_notes.texts().save_now(campaign, note)
            }))
    }
}
