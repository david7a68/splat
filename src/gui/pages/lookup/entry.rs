//! The entry that Lookup shows, compact, drawn by the same view as World's reader.
use crate::gui::pages::reader::entry;
use crate::gui::pages::world::reader::{Host, lookup_header, render_reader};
use crate::gui::theme::{L, READER_MEASURE, S};
use crate::gui::{SplatRoot, kit};
use crate::lookup::{ContentIndex, NoteFile};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

pub(super) fn render(
    root: &mut SplatRoot,
    position: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(index) = root.app.lookup.index() else {
        return div().into_any_element();
    };
    let Some(item) = index.items.get(position) else {
        return div().into_any_element();
    };
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return without_campaign(root, index, position, cx);
    };
    let id = item.entry.id;
    let app = &mut root.app;
    app.lookup.reader.compact = true;
    app.lookup.reader.open_item(item);
    let deleted = super::super::trackers::history::results(root, id, cx);
    let results = results(root, Some(id), deleted, cx);
    let lock = super::panel::opens(&root.app).and_then(|(_, blocked)| blocked);
    let lock = lock.map(|reason| kit::secondary_text(reason).pb(S));
    let (body, stopped, pin_in_menu) =
        render_reader(root, Host::Lookup, position, &index, &campaign, window, cx);
    let header = lookup_header(root, position, &index, &campaign, pin_in_menu, window, cx);
    let pane = pane(root, id, index.reader_title(item))
        .header(header)
        .children(lock)
        .child(body);
    let footer = stopped.message.into_iter().chain(results).collect();
    let pane = pane.messages(footer).compared(stopped.compared);
    pane.into_any_element()
}

fn pane(root: &mut SplatRoot, id: uuid::Uuid, title: &str) -> kit::Pane {
    let jump = &mut root.pages.lookup.jump;
    kit::Pane::new(("lookup-entry", id.as_u128() as u64))
        .scroll_ruled(&jump.scroll(id))
        .foot(L)
        .find_in_header(&jump.find, title.to_owned())
}

/// A rule or a package's entry, which the DM can only read.
fn without_campaign(
    root: &mut SplatRoot,
    index: std::sync::Arc<ContentIndex>,
    position: usize,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = index.items[position].clone();
    let id = item.entry.id;
    crate::gui::pages::world::reader::ask_link_heading(root, Host::Lookup, id);
    let follow = kit::on_edit(cx, |root, to: &crate::lookup::card::Destination| {
        root.app.lookup.open_destination(to);
        root.ctx.request_repaint();
    });
    let jump = &mut root.pages.lookup.jump;
    let id_of = |name| (name, id.as_u128() as u64);
    let reader = entry::EntryView::of_item(id_of("lookup-entry-view"), index, position, None)
        .on_note(follow)
        .jump_in(&jump.scroll(id))
        .lands(jump.asked.landing())
        .find(&jump.find);
    let file = NoteFile::of(&item.entry);
    let top = kit::flex_row()
        .items_start()
        .max_w(READER_MEASURE)
        .child(div().flex_1().child(entry::lookup_subtitle(
            &item,
            None,
            item.file_clue.as_deref(),
        )))
        .children(entry::art_beside(&item.entry, cx));
    let body = kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(
            id_of("lookup-body"),
            Some(file),
        ))
        .child(top)
        .child(reader)
        .child(kit::markdown::select::end());
    let name = entry::name_line(
        &item.entry.name,
        item.file_clue.as_deref().map(str::to_owned),
    );
    pane(root, id, &item.entry.name)
        .header(name)
        .child(body)
        .into_any_element()
}

/// The results of Lookup's reader, then `others`. With no entry on show, the unsaved words of
/// a note that is gone still have their place here. On the DM screen, the screen draws them.
pub(super) fn results(
    root: &mut SplatRoot,
    open: Option<uuid::Uuid>,
    others: Vec<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let mut lines = crate::gui::pages::world::note_acts(root, Host::Lookup, open, cx);
    lines.extend(others);
    if root.app.page == crate::Page::Screen {
        super::super::screen::embed(root, lines);
        return Vec::new();
    }
    lines
}
