//! A short receipt for a clipboard write. The caller keeps it with the object that was copied.
use gpui::{App, ClipboardItem, Window};
use std::time::{Duration, Instant};

const DISPLAY: Duration = Duration::from_secs(2);

pub struct Copied<T> {
    owner: T,
    at: Instant,
}

impl<T> Copied<T> {
    pub fn write(owner: T, text: String, window: &mut Window, cx: &mut App) -> Self {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let at = Instant::now();
        window.refresh();
        // A second copy gets its own full interval even if the first timer is still pending.
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(DISPLAY).await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
        Self { owner, at }
    }

    pub fn owner(&self) -> Option<&T> {
        (self.at.elapsed() < DISPLAY).then_some(&self.owner)
    }
}
