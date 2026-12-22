//! The results of acts on notes, with their Undo, for the World page and Lookup.
use super::{SplatRoot, reader::Host, world};
use crate::design::Acts;
use crate::gui::{kit, kit::acts::Guard};
use crate::world::texts::DraftUse;
use gpui::{AnyElement, Context, IntoElement};
use uuid::Uuid;

/// Tells the file store the unsaved words of the whole app: no file act may break a link in them.
pub(super) fn protect(root: &mut SplatRoot) {
    let Some((campaign, _)) = world(root) else {
        return;
    };
    let app = &mut root.app;
    let mut drafts = app.world_page.draft_uses();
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
    if app.library.dirty()
        && let Some(file) = app.library.open_file()
    {
        drafts.push(DraftUse {
            note: None,
            path: crate::world::indexed_path(&campaign.path, &file),
            words: app.library.draft_text().to_owned(),
        });
    }
    app.world_notes.texts().set_drafts(drafts);
    app.world_page.files.npc_waits = [
        app.world_page.has_generated(),
        app.lookup.npc.is_some() || !app.lookup.acts.is_empty(),
    ];
}

fn guard() -> Guard {
    Guard {
        blocked: None,
        allow: |root| {
            protect(root);
            true
        },
    }
}

/// The results of the shown note, and the unsaved words of notes that are gone.
pub(crate) fn note_acts(
    root: &mut SplatRoot,
    host: Host,
    open: Option<Uuid>,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    if let Some(words) = root.app.world_page.files.copy.take() {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
    }
    let (id, files_id) = match host {
        Host::World => ("world-result", "world-file-result"),
        Host::Lookup => ("lookup-result", "lookup-file-result"),
    };
    let files = &root.app.world_page.files;
    let acts = files.acts.newest_first();
    let acts = acts.filter(|act| {
        Acts::is_refusal(act) || files.shows_act(&act.object, open, host == Host::World)
    });
    let mut lines = kit::acts::guarded(
        files_id,
        scope,
        acts,
        cx,
        |root| &mut root.app.world_page.files,
        |files| &mut files.acts,
        guard(),
    );
    let (reader, store): (_, fn(&mut SplatRoot) -> &mut crate::world::Reader) = match host {
        Host::World => (&root.app.world_page.reader, |root| {
            &mut root.app.world_page.reader
        }),
        Host::Lookup => (&root.app.lookup.reader, |root| &mut root.app.lookup.reader),
    };
    let acts = reader.acts.newest_first();
    let acts = acts.filter(|act| Acts::is_refusal(act) || reader.shows_act(&act.object, open));
    lines.extend(kit::acts::guarded(
        id,
        scope,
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
        let message = kit::Message::new(kit::Tone::Warning, waiting.message)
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
    let scope = &super::detail_scope();
    let page = &root.app.world_page;
    let acts = page.acts.newest_first();
    let acts = acts.filter(|act| Acts::is_refusal(act) || page.shows_act(&act.object));
    let mut lines = kit::acts(
        "world-page-result",
        scope,
        acts,
        cx,
        |root| &mut root.app.world_page,
        |page| &mut page.acts,
    );
    if let Some((campaign, note)) = root.app.campaigns.active_id().zip(open) {
        let threads = &root.pages.world.threads;
        let acts = threads.acts.newest_first();
        lines.extend(kit::acts(
            "world-thread-draft-result",
            scope,
            acts.filter(|act| super::threads::Fields::is_of(&act.object, campaign, note)),
            cx,
            |root| &mut root.pages.world.threads,
            |threads| &mut threads.acts,
        ));
        let acts = root.app.sessions.thread_acts.newest_first();
        lines.extend(kit::acts(
            "world-thread-result",
            scope,
            acts.filter(|act| Acts::is_refusal(act) || act.object.contains(&note.to_string())),
            cx,
            |root| &mut root.app.sessions,
            |sessions| &mut sessions.thread_acts,
        ));
    }
    lines.extend(note_acts(root, Host::World, open, scope, cx));
    lines
}
