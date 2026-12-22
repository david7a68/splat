//! The Reader: entries and notes shown as reference (`src/markdown_view.rs`,
//! `src/markdown_source.rs`, `src/content_ui/`). Its Markdown view is `kit::markdown`; the
pub mod entry;

use crate::gui::SplatRoot;
use gpui::{Context, Window};

#[derive(Default)]
pub struct State {
    #[cfg(test)]
    pub(crate) preview: Option<Preview>,
    #[cfg(test)]
    pub(crate) isolated: bool,
}

#[cfg(test)]
pub(crate) type Preview =
    std::rc::Rc<dyn Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> gpui::AnyElement>;

pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    cx.set_global(crate::gui::kit::markdown::Host(root.ctx.clone()));
}

#[cfg(test)]
pub(crate) fn render_preview(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    let preview = root.pages.reader.preview.clone()?;
    Some(preview(root, window, cx))
}

#[cfg(test)]
pub(crate) mod tests;
