//! The Reader: entries and notes shown as reference.
pub mod entry {
    use crate::gui::kit;
    use crate::lookup::ContentIndex;
    use gpui::{AnyElement, ElementId, IntoElement, ScrollHandle};
    pub(crate) use splat_entry_view::*;
    use std::sync::Arc;

    pub(crate) fn pinned(
        tile: &str,
        index: Arc<ContentIndex>,
        at: usize,
        (scroll, find): (&ScrollHandle, &kit::FindHandle),
        follow: OnNote,
        bold: OnNamed,
        (member, roster, size): (Option<Member>, Option<RosterWords>, kit::ProseSize),
    ) -> AnyElement {
        let item = &index.items[at];
        if item.is_note() {
            let id = ElementId::Name(format!("screen-{tile}-text").into());
            return crate::gui::pages::world::reader::pinned_note(
                id,
                index,
                at,
                (scroll, find),
                follow,
                (bold, size),
            );
        }
        let id = ElementId::Name(format!("screen-{tile}-entry-{}", item.entry.id).into());
        EntryView::of_item(id, index, at, roster)
            .jump_in(scroll)
            .find(find)
            .member(member)
            .tile(size, follow, bold)
            .into_any_element()
    }

    #[cfg(test)]
    mod tests;

    #[cfg(test)]
    pub(crate) fn quiet_frame(
        shell: &mut crate::gui::harness::Shell,
        host: &str,
    ) -> Result<(), String> {
        let first = frame_work(shell);
        if first.is_none() {
            return Ok(());
        }
        let Some(second) = frame_work(shell) else {
            return Ok(());
        };
        Err(format!(
            "{host}: a frame where nothing changed did work over an entry's words, in two frames: \
             {first:?} and {second:?} \
             ([parse, reading, text, compare, scope, rank, search row, closure, user, folder note])"
        ))
    }

    #[cfg(test)]
    fn frame_work(shell: &mut crate::gui::harness::Shell) -> Option<Vec<usize>> {
        let before = crate::library::view::entry_work_done();
        shell.update(|_, _, cx| cx.notify());
        let after = crate::library::view::entry_work_done();
        let work: Vec<_> = before
            .iter()
            .zip(after)
            .map(|(before, after)| after - before)
            .collect();
        work.iter().any(|n| *n > 0).then_some(work)
    }
}

use crate::gui::SplatRoot;
use gpui::{Context, Window};

#[cfg(test)]
#[derive(Default)]
pub struct State {
    pub(crate) preview: Option<Preview>,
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
