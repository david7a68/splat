//! The entry Lookup shows: Lookup's own `world::Reader`,
//! compact, drawn by the same view as World's reader (`world::reader::render_reader` with
//! `Host::Lookup`): the title line with Edit, Start fight or Add to fight and Add to Log, the Log
//! field, the faults and their repairs, the value rows with Change, the NPC's edit form, the
//! entry as the reader shows every entry (stat block, facts, sections, related entries, the end
//! sections), what other notes say, and a house rule note's tracker history. Its results and
//! their Undo, and the history's, sit in the pane's footer, so a result never moves the text.
use crate::gui::pages::world::reader::{Host, render_reader, session_header};
use crate::gui::theme::S;
use crate::gui::{SplatRoot, kit};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

/// The entry at `position`, in a pane whose footer holds the reader's messages.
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
        return without_campaign(root, position, cx);
    };
    let id = item.entry.id;
    // Lookup and World share the note controls. Each reader owns its view.
    let app = &mut root.app;
    app.lookup.reader.compact = true;
    app.lookup.reader.open_item(item);
    let scope = root.pages.lookup.undo_scope();
    let deleted = super::super::trackers::history::results(root, id, &scope, cx);
    let footer = results(root, Some(id), deleted, cx);
    // The open action's lock, once above the entry, from the text edge (ruling R35).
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
    let find = root.pages.lookup.jump.find.clone();
    let pane = kit::Pane::new(("lookup-entry", id.as_u128() as u64))
        .flush()
        .scroll_ruled(&root.pages.lookup.jump.scroll(id))
        .find_in_header(&find)
        .children(lock)
        .child(body)
        .messages(footer);
    session_header(pane, root, Host::Lookup, item, cx).into_any_element()
}

/// An entry read with no campaign open (a built-in spell, a package's creature): its title and
/// kind line, then the entry as the reader shows it. Nothing can be edited or added to a fight.
fn without_campaign(
    root: &mut SplatRoot,
    position: usize,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(index) = root.app.lookup.index() else {
        return div().into_any_element();
    };
    let item = &index.items[position];
    let id = item.entry.id;
    crate::gui::pages::world::reader::ask_link_heading(root, Host::Lookup, id);
    // The entry by its id, in the index at the press.
    let open = kit::on_edit(
        cx,
        |root, link: &crate::gui::pages::reader::entry::EntryLink| {
            let at = root
                .app
                .lookup
                .index()
                .and_then(|index| link.place_in(&index));
            if let Some(nav) = at.and_then(|at| root.app.lookup.reader.go_to(at)) {
                root.app.lookup.follow_nav(nav);
            }
        },
    );
    let follow = kit::on_edit(cx, move |root, to: &crate::lookup::card::Destination| {
        let SplatRoot { app, ctx, .. } = root;
        app.lookup.open_destination(to);
        ctx.request_repaint();
    });
    let reader = crate::gui::pages::reader::entry::EntryView::of_item(
        ("lookup-entry-view", id.as_u128() as u64),
        index.clone(),
        position,
        crate::gui::pages::reader::entry::index_links(index.clone()),
    )
    .on_open(move |link, window, cx| open(link, window, cx))
    .on_note(follow)
    .jump_in(&root.pages.lookup.jump.scroll(id))
    .lands(root.pages.lookup.jump.asked.landing())
    .find(&root.pages.lookup.jump.find);
    kit::Pane::new(("lookup-entry", id.as_u128() as u64))
        .flush()
        .scroll_ruled(&root.pages.lookup.jump.scroll(id))
        .find_in_header(&root.pages.lookup.jump.find)
        .child(
            kit::v_flex()
                .relative()
                .child(kit::markdown::select::entry(
                    ("lookup-body", id.as_u128() as u64),
                    Some(crate::lookup::NoteFile::of(&item.entry)),
                ))
                .child(crate::gui::pages::reader::entry::lookup_head(
                    item,
                    &item.entry.name,
                    cx,
                ))
                .child(reader)
                .child(kit::markdown::select::end()),
        )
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
    let scope = root.pages.lookup.undo_scope();
    let mut lines = crate::gui::pages::world::note_acts(root, Host::Lookup, open, &scope, cx);
    lines.extend(others);
    if root.app.page == crate::Page::Screen {
        super::super::screen::embed(root, lines);
        return Vec::new();
    }
    lines
}
