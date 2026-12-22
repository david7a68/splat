//! The entry Lookup shows: Lookup's own `world::Reader`,
//! compact, drawn by the same view as World's reader (`world::reader::render_reader` with
use crate::design::outcome::{Messages, Press};
use crate::gui::pages::reader::entry;
use crate::gui::pages::world::reader::{Host, render_reader, session_header};
use crate::gui::theme::S;
use crate::gui::{SplatRoot, kit};
use crate::lookup::{ContentIndex, NoteFile};
use crate::world::FooterAct;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

pub(super) fn render(
    root: &mut SplatRoot,
    position: usize,
    width: gpui::Pixels,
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
    app.lookup.reader.check_disk(&index, Some(&campaign));
    let history =
        kit::messages::Footer::new(("lookup-reader-footer", id.as_u128() as u64), window, cx);
    let lines = {
        let frame = &history.frame;
        let mut messages = Messages::new();
        app.world_page
            .creations
            .messages(frame, &mut messages, item, &index, &app.lookup.reader);
        app.lookup.reader.footer(
            frame,
            &mut messages,
            item,
            &index,
            Some(&campaign),
            (
                app.encounters.run().and_then(|run| run.save_problem()),
                app.world_page.creations.checking(),
            ),
        );
        messages.into_plain()
    };
    let lines = Host::Lookup.receipts(root, lines);
    let press = kit::messages::handler(cx, move |root, press, window, cx| {
        footer_press(root, press, Some(id), window, cx);
    });
    let deleted =
        super::super::trackers::history::results(root, id, &root.pages.lookup.undo_scope(), cx);
    let footer = if root.app.page == crate::Page::Screen {
        super::super::screen::embed(root, deleted);
        super::super::screen::embedded_results(root, window, cx, history, lines, press)
    } else {
        let mut footer = kit::messages::lines_in(
            history,
            &root.pages.lookup.undo_scope(),
            lines,
            root.pages.lookup.jump.footer_room(width),
            window,
            cx,
            press,
        );
        footer.extend(deleted);
        footer
    };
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

pub(super) fn gone_lines(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let campaign = root.app.lookup.campaign().map(|campaign| campaign.id);
    let history = kit::messages::Footer::new("lookup-footer", window, cx);
    let lines = {
        let frame = &history.frame;
        let mut messages = Messages::new();
        root.app
            .lookup
            .reader
            .gone_log_messages(frame, &mut messages, campaign);
        messages.into_plain()
    };
    let lines = Host::Lookup.receipts(root, lines);
    super::super::screen::embedded_results(
        root,
        window,
        cx,
        history,
        lines,
        kit::messages::handler(cx, |root, press, window, cx| {
            footer_press(root, press, None, window, cx);
        }),
    )
}

fn footer_press(
    root: &mut SplatRoot,
    press: Press<FooterAct>,
    open: Option<uuid::Uuid>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if press.id == FooterAct::UndoLinks {
        root.undo_links(Host::Lookup, press.ticket, cx);
        return;
    }
    if let FooterAct::UndoCreation(id) = press.id {
        root.undo_creation(id, press.ticket, cx);
        return;
    }
    let Some(campaign) = root.app.lookup.campaign().cloned() else {
        return;
    };
    let owner = (campaign.id, press.id.clone(), press.ticket_order());
    let (nav, effect) = root.app.lookup.reader.footer_press(
        press,
        open,
        &campaign,
        Some(&root.app.world_page.reader),
    );
    if let Some(nav) = nav {
        root.app.lookup.follow_nav(nav);
    }
    root.reader_effect(Host::Lookup, owner, effect, window, cx);
}
