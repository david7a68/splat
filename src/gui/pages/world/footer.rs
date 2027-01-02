//! The results of acts on notes, with their Undo, for the World page and Lookup.
use super::{SplatRoot, reader::Host, world};
use crate::gui::pages::encounters::add_to;
use crate::gui::{kit, kit::acts::Guard};
use crate::world::texts::DraftUse;
use gpui::{AnyElement, Context, IntoElement};
use uuid::Uuid;

/// Tells the file store the unsaved words of the whole app: no file act may break a link in them.
pub(crate) fn protect(root: &mut SplatRoot) {
    root.app.encounters.protect_rosters();
    let Some((campaign, _)) = world(root) else {
        return;
    };
    let app = &mut root.app;
    let mut drafts = app.world_page.draft_uses();
    drafts.extend(app.world_notes.link_uses(campaign.id));
    drafts.extend(app.world_page.reader.draft_uses());
    drafts.extend(app.lookup.reader.draft_uses());
    drafts.extend(
        app.lookup
            .generated_card()
            .and_then(|card| Some(card.place.as_ref()?.draft_use())),
    );
    drafts.extend(root.pages.world.thread_uses(campaign.id));
    drafts.extend(app.sessions.draft_uses(&campaign.path, &app.timeline));
    drafts.extend(app.encounters.draft_uses());
    drafts.extend(root.pages.canvas.protect_text(campaign.id));
    drafts.extend(root.pages.canvas.label_uses());
    let recovery = app.recovery.campaign.as_ref().map(|file| &file.drafts);
    let library = app.library.protected_words(&app.campaigns, recovery);
    drafts.extend(library.map(|(file, words)| {
        let path = crate::world::indexed_path(&campaign.path, &file);
        DraftUse::in_file(path, words)
    }));
    let character = app.party.by_hand.unsaved_note();
    drafts.extend(character.map(|(id, path, text)| DraftUse {
        note: Some(*id),
        ..DraftUse::in_file(path.clone(), text.clone())
    }));
    app.world_notes.set_drafts(drafts);
    app.world_page.files.npc_waits = [
        app.world_page.held_npc().is_some(),
        app.lookup.generated().is_some()
            || app.lookup.acts.newest_first().any(|act| !act.dismissed),
    ];
}

pub(crate) fn guard() -> Guard {
    Guard {
        blocked: None,
        allow: |root| {
            protect(root);
            true
        },
    }
}

/// The results of the acts on the file of the shown note, and with `gone` those of deleted notes.
pub(crate) fn file_acts(
    root: &mut SplatRoot,
    id: &'static str,
    open: Option<Uuid>,
    gone: bool,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    if let Some(words) = root.app.world_page.files.copy.take() {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
    }
    let files = &root.app.world_page.files;
    kit::acts::guarded(
        id,
        (files.acts).shown(|owner| files.shows_act(owner, open, gone)),
        cx,
        |root| &mut root.app.world_page.files,
        |files| &mut files.acts,
        guard(),
    )
}

/// The results of the shown note, and the unsaved words of notes that are gone.
pub(crate) fn note_acts(
    root: &mut SplatRoot,
    host: Host,
    open: Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let (id, files_id, from) = match host {
        Host::World => ("world-result", "world-file-result", add_to::From::World),
        Host::Lookup => ("lookup-result", "lookup-file-result", add_to::From::Lookup),
    };
    let mut lines = add_to::results(root, from, cx);
    lines.extend(file_acts(root, files_id, open, host == Host::World, cx));
    let (reader, store): (_, fn(&mut SplatRoot) -> &mut crate::world::Reader) = match host {
        Host::World => (&root.app.world_page.reader, |root| {
            &mut root.app.world_page.reader
        }),
        Host::Lookup => (&root.app.lookup.reader, |root| &mut root.app.lookup.reader),
    };
    let acts = (reader.acts).shown(|owner| reader.shows_act(owner, open));
    lines.extend(kit::acts::guarded(
        id,
        acts,
        cx,
        store,
        |reader| &mut reader.acts,
        guard(),
    ));
    for waiting in reader.waiting() {
        let (note, part) = (waiting.note, waiting.part);
        let id = |act: &str| host.id(format!("world-waiting-{act}-{note}-{}", part.key()));
        let discard = kit::Button::quiet(id("discard"), "Discard")
            .density(crate::gui::theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                host.reader(root).discard_waiting(note, part);
            }));
        let mut message = kit::Message::new(kit::Tone::Warning, waiting.message);
        if let Some(label) = waiting.repair {
            let check = kit::Button::secondary(id("check"), label)
                .density(crate::gui::theme::Density::Read)
                .on_click(super::act(cx, move |root, _, index, _, _| {
                    if let Some(copy) = index
                        .world_copies(note)
                        .and_then(|copies| copies.iter().find(|copy| copy.campaign_note()))
                        && let Some(at) = index.at_path(copy.path())
                    {
                        host.go(root, index, at);
                    }
                }));
            message = message.action(check);
        }
        let message = message
            .copy_draft(id("copy"), waiting.words)
            .action(discard);
        lines.push(message.into_any_element());
    }
    lines
}

/// Every result that the World page shows in its pane.
pub(super) fn page_acts(
    root: &mut SplatRoot,
    open: Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let shown = open.unwrap_or_default();
    root.app.sessions.thread_acts.open(shown);
    let page = &root.app.world_page;
    let acts = page.acts.shown(|owner| page.shows_act(owner));
    let mut lines = kit::acts(
        "world-page-result",
        acts,
        cx,
        |root| &mut root.app.world_page,
        |page| &mut page.acts,
    );
    if let Some((campaign, note)) = root.app.campaigns.active_id().zip(open) {
        let threads = &root.pages.world.threads;
        lines.extend(kit::acts(
            "world-thread-draft-result",
            (threads.acts).shown(|owner| super::threads::Fields::is_of(owner, campaign, note)),
            cx,
            |root| &mut root.pages.world.threads,
            |threads| &mut threads.acts,
        ));
        let (note, acts) = (note.to_string(), &root.app.sessions.thread_acts);
        lines.extend(kit::acts(
            "world-thread-result",
            acts.shown(|owner| owner.contains(&note)),
            cx,
            |root| &mut root.app.sessions,
            |sessions| &mut sessions.thread_acts,
        ));
    }
    lines.extend(note_acts(root, Host::World, open, cx));
    lines
}
