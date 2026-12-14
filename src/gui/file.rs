//! File links from every page report to the window that opened them.
use super::{SplatRoot, icons, kit, theme};
use gpui::{Context, InteractiveElement, IntoElement, ParentElement};
use kit::{IconButton, Message, OpenFile, Tone, WithTooltip};

/// The last file link that failed in this window. Dropping the warning cancels its check.
pub(crate) struct Warning {
    file: OpenFile,
    words: String,
    missing_copy: bool,
    _watch: gpui::Task<()>,
}

impl SplatRoot {
    pub(crate) fn open_file(&mut self, file: &OpenFile, cx: &mut Context<Self>) {
        match file.url() {
            Ok(url) => {
                if self
                    .file_warning
                    .as_ref()
                    .is_some_and(|w| w.file.path() == file.path())
                {
                    self.file_warning = None;
                }
                #[cfg(not(test))]
                cx.open_url(&url);
                #[cfg(test)]
                self.opened_files.push(url);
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
                // Check just this file while the warning is up. Its return clears the warning
                // without opening anything. A fresh press always checks again immediately.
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
                self.file_warning = Some(Warning {
                    file: file.clone(),
                    missing_copy,
                    words,
                    _watch: watch,
                });
            }
        }
        cx.notify();
    }

    fn check_warning(&mut self, cx: &mut Context<Self>) {
        let Some(warning) = &mut self.file_warning else {
            return;
        };
        match warning.file.url() {
            Ok(_) => self.file_warning = None,
            Err(_)
                if warning.missing_copy
                    && matches!(warning.file.path().try_exists(), Ok(false)) =>
            {
                return;
            }
            Err(words) if words == warning.words => return,
            Err(words) => warning.words = words,
        }
        cx.notify();
    }

    pub(crate) fn file_notice(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let warning = self.file_warning.as_ref()?;
        let path = warning.file.path().display().to_string();
        let line = kit::text::path_line(theme::Type::Small, theme::colors().muted, path.clone())
            .id("file-warning-path")
            .with_tooltip(path);
        let close = IconButton::new("file-warning-close", icons::CLOSE, "Dismiss file warning")
            .on_click(kit::clicked(cx, |root| root.file_warning = None));
        Some(
            kit::status::page_notice().child(
                Message::new(Tone::Warning, warning.words.clone())
                    .detail(line)
                    .dismiss(close),
            ),
        )
    }
}
