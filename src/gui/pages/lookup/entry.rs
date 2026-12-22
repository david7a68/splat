//! The entry Lookup shows: Lookup's own `world::Reader`,
//! compact, drawn by the same view as World's reader (`world::reader::render_reader` with
use crate::gui::pages::reader::entry;
use crate::gui::pages::world::reader::{Host, render_reader, session_header};
use crate::gui::theme::S;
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
    let scope = root.pages.lookup.undo_scope();
    let deleted = super::super::trackers::history::results(root, id, &scope, cx);
    let footer = results(root, Some(id), deleted, cx);
    let lock = root
        .app
        .lookup
        .open_reason()
        .map(|reason| kit::secondary_text(reason).pb(S));
    let body = render_reader(
        root,
        Host::Lookup,
        (item, position),
        &index,
        &campaign,
        window,
        cx,
    );
    let pane = pane(root, id).children(lock).child(body).messages(footer);
    session_header(pane, root, Host::Lookup, item, cx).into_any_element()
}

fn pane(root: &mut SplatRoot, id: uuid::Uuid) -> kit::Pane {
    let jump = &mut root.pages.lookup.jump;
    kit::Pane::new(("lookup-entry", id.as_u128() as u64))
        .flush()
        .scroll_ruled(&jump.scroll(id))
        .find_in_header(&jump.find)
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
    let open = kit::on_edit(cx, |root, link: &entry::EntryLink| {
        let index = root.app.lookup.index();
        if let Some(at) = index.and_then(|index| link.place_in(&index)) {
            root.app.lookup.open_position(at);
        }
    });
    let follow = kit::on_edit(cx, |root, to: &crate::lookup::card::Destination| {
        root.app.lookup.open_destination(to);
        root.ctx.request_repaint();
    });
    let jump = &mut root.pages.lookup.jump;
    let id_of = |name| (name, id.as_u128() as u64);
    let reader =
        entry::EntryView::of_item(id_of("lookup-entry-view"), index.clone(), position, index)
            .on_open(open)
            .on_note(follow)
            .jump_in(&jump.scroll(id))
            .lands(jump.asked.landing())
            .find(&jump.find);
    let file = NoteFile::of(&item.entry);
    let body = kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(
            id_of("lookup-body"),
            Some(file),
        ))
        .child(entry::lookup_head(&item, &item.entry.name, cx))
        .child(reader)
        .child(kit::markdown::select::end());
    pane(root, id).child(body).into_any_element()
}

/// The results of Lookup's reader, then `others`. With no entry on show, the unsaved words of
/// a note that is gone still have their place here. On the DM screen, the screen draws them.
pub(super) fn results(
    root: &mut SplatRoot,
    open: Option<uuid::Uuid>,
    others: Vec<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let scope = root.pages.lookup.undo_scope();
    let mut lines = crate::gui::pages::world::note_acts(root, Host::Lookup, open, &scope, cx);
    lines.extend(others);
    if root.app.page == crate::Page::Screen {
        super::super::screen::embed(root, lines);
        return Vec::new();
    }
    lines
}
