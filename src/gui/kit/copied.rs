use gpui::{App, ClipboardItem, Window};
use std::time::{Duration, Instant};

const DISPLAY: Duration = Duration::from_secs(2);

pub struct Copied<T> {
    owner: T,
    at: Instant,
    // On Linux the last clipboard handle must stay alive to serve paste requests.
    #[cfg(not(test))]
    _files: Option<Box<arboard::Clipboard>>,
}

/// A clipboard that takes no words, as X11 can do without a message.
#[cfg(test)]
pub struct Refuses;
#[cfg(test)]
impl gpui::Global for Refuses {}

/// Copy words that the caller then takes away. False: the clipboard does not have them.
pub fn write_checked(text: &str, cx: &mut App) -> bool {
    #[cfg(test)]
    let takes = !cx.has_global::<Refuses>();
    #[cfg(not(test))]
    let takes = true;
    if takes {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    }
    let now = cx.read_from_clipboard().and_then(|item| item.text());
    now.as_deref() == Some(text)
}

impl<T> Copied<T> {
    pub fn write(owner: T, text: String, window: &mut Window, cx: &mut App) -> Self {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        Self::receipt(owner, window, cx)
    }

    pub fn file(
        owner: T,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("Cannot find {}.", path.display()));
        }
        #[cfg(test)]
        {
            cx.write_to_clipboard(
                gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(vec![path].into())).into(),
            );
            Ok(Self::receipt(owner, window, cx))
        }
        #[cfg(not(test))]
        {
            let failed = |error| format!("Could not copy {}. {error}", path.display());
            let mut clipboard = arboard::Clipboard::new().map_err(failed)?;
            clipboard
                .set()
                .file_list(std::slice::from_ref(&path))
                .map_err(failed)?;
            let mut receipt = Self::receipt(owner, window, cx);
            receipt._files = Some(Box::new(clipboard));
            Ok(receipt)
        }
    }

    fn receipt(owner: T, window: &mut Window, cx: &mut App) -> Self {
        let at = Instant::now();
        window.refresh();
        // A second copy gets its own full interval even if the first timer is still pending.
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(DISPLAY).await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
        Self {
            owner,
            at,
            #[cfg(not(test))]
            _files: None,
        }
    }

    pub fn owner(&self) -> Option<&T> {
        (self.at.elapsed() < DISPLAY).then_some(&self.owner)
    }
}
