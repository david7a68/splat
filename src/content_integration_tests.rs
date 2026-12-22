use super::*;
use crate::fixtures::{Seed, World};
use crate::state_context::StateContext;

#[test]
fn package_copy_keeps_original_entries_encounters_and_byte_exact_undo() {
    let temp = tempfile::tempdir().unwrap();
    let world = World::build(
        temp.path(),
        &temp.path().join("cache"),
        "copy-test",
        Seed::Campaign,
    )
    .unwrap();
    let app = world.app();
    content_workspace::package_copy_keeps_original_entries_encounters_and_byte_exact_undo(
        &temp,
        &app.campaigns.modules()[0],
        app.campaigns.active_campaign().unwrap(),
    );
}

#[test]
fn iter14_e_changed_files_end_every_undo_result() {
    let temp = tempfile::tempdir().unwrap();
    let world = World::build(
        temp.path(),
        &temp.path().join("cache"),
        "undo-ends",
        Seed::Campaign,
    )
    .unwrap();
    let mut app = world.app();
    let mut campaigns = std::mem::take(&mut app.campaigns);
    let frame_context = StateContext::new();
    library::iter14_e_changed_files_end_every_undo_result(
        &temp,
        &mut campaigns,
        |campaigns, library, ctx| {
            app.campaigns = std::mem::take(campaigns);
            app.library = library;
            app.route(ctx);
            app.begin_draw();
            *campaigns = std::mem::take(&mut app.campaigns);
            std::mem::take(&mut app.library)
        },
        |library, campaigns| library.begin(&frame_context, campaigns),
    );
}

#[test]
fn applied_changes_reload_the_catalogue_and_failures_are_shown() {
    campaign_content::applied_changes_reload_the_catalogue_and_failures_are_shown(|content| {
        let app = Splat {
            campaign_content: content,
            ..Default::default()
        };
        assert_eq!(app.blocked_switch(), Some("Wait until Apply has finished."));
        app.campaign_content
    });
}

#[test]
fn each_window_has_one_world_store_before_and_after_routing() {
    use world::texts::{Place, STORES_MADE};
    let temp = tempfile::tempdir().unwrap();
    let window = World::build(
        temp.path(),
        &temp.path().join("cache"),
        "world-store",
        Seed::Campaign,
    )
    .unwrap();
    let start = STORES_MADE.get();
    let mut app = window.app();
    app.restore();
    let campaign = app.campaigns.active_campaign().unwrap();
    let id = world::create_entry(&campaign, "Harbour", &world::WorldType::NPC).unwrap();
    let index = lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
    let item = &index.items[index.position(id).unwrap()];
    let path = campaign.path.join(&item.entry.path);
    let saved = std::fs::read_to_string(&path).unwrap();
    let (header, _) = saved.split_once("## Appearance\n").unwrap();
    let expected = format!("{header}From Lookup");
    let texts = app.lookup.reader.texts();
    texts.view(&campaign, item, Place::Lookup).unwrap();
    texts.edited(campaign.id, id, Place::Lookup, "From Lookup");
    let observe = |app: &Splat| {
        let hosts = [
            app.world_notes.texts(),
            app.world_page.reader.texts(),
            app.lookup.reader.texts(),
            app.encounters.world_texts(),
        ];
        let drafts = hosts.map(|texts| {
            if texts.unsaved_at(id, Place::Lookup) {
                texts.words_of(campaign.id, id)
            } else {
                None
            }
        });
        (STORES_MADE.get() - start, drafts)
    };
    let before = observe(&app);
    let ctx = StateContext::new();
    for _ in 0..2 {
        app.route(&ctx);
        app.world_page.follow_campaign(campaign.id);
        app.begin_draw();
        app.world_notes
            .texts()
            .view(&campaign, item, Place::World)
            .unwrap();
    }
    let after = observe(&app);
    let mut other = window.app();
    let isolated = observe(&other);
    app.collect_drafts(&mut Default::default(), &ctx);
    app.recovery.campaign.as_mut().unwrap().save(None);
    other.restore();
    other.collect_drafts(&mut Default::default(), &ctx);
    let recovered = observe(&other);
    other.flush_for_close();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        expected,
        "close writes the recovered words and preserves the note header"
    );
    let words = || std::array::from_fn(|_| Some("From Lookup".to_owned()));
    let clean = || std::array::from_fn(|_| None);
    assert_eq!(
        [before, after, isolated, recovered, observe(&other)],
        [
            (1, words()),
            (1, words()),
            (2, clean()),
            (2, words()),
            (2, clean())
        ],
        "one World store per window across the first frames"
    );

    // A full disk stopped three notes. One still fails, another changed outside Splat.
    let ids = ["Pier", "Beacon", "Ferry", "Tide"]
        .map(|name| world::create_entry(&campaign, name, &world::WorldType::NONE).unwrap());
    let [_, changed, retry, pending] = ids;
    let index = lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
    let texts = other.world_notes.texts().clone();
    let item = |id| &index.items[index.position(id).unwrap()];
    let path = |id| campaign.path.join(&item(id).entry.path);
    for id in ids {
        texts.view(&campaign, item(id), Place::World).unwrap();
        if id != pending {
            texts.edited(campaign.id, id, Place::Lookup, "High water");
            texts.fail_writes(campaign.id, id, Some(28));
        }
    }
    texts.save_pending();
    texts.fail_writes(campaign.id, retry, None);
    texts.fail_writes(campaign.id, changed, None);
    let failing = &splat_content_ui::note_draft::FAILING_FILE;
    failing.set(Some((path(ids[0]), 28)));
    splat_campaign::file_batch::outside::write(path(changed), "# Beacon\nOutside").unwrap();
    // Neither the timer nor a rename check should use the close retry.
    texts.save_pending();
    texts.edited(campaign.id, pending, Place::World, "Low water");
    let before = texts.writes();
    let attempts = || ids.map(|id| texts.save_attempts(campaign.id, id));
    let tried = attempts();
    other.flush_for_close();
    let files = ids.map(|id| std::fs::read_to_string(path(id)).unwrap());
    let held = ids.map(|id| {
        other
            .world_note_unsaved(id)
            .then(|| texts.words_of(campaign.id, id).unwrap())
    });
    let conflict = texts.disk(campaign.id, changed);
    let written = texts.writes() - before;
    failing.set(None);
    let expected_files = [
        "# Pier\n",
        "# Beacon\nOutside",
        "# Ferry\nHigh water",
        "# Tide\nLow water",
    ];
    let waiting = Some("High water".to_owned());
    assert_eq!(
        (tried, attempts(), written, files, held, conflict.as_deref()),
        (
            [1, 1, 1, 0],
            [2, 2, 2, 1],
            2,
            expected_files.map(String::from),
            [waiting.clone(), waiting, None, None],
            Some("# Beacon\nOutside"),
        ),
        "close tries each World draft once and keeps both failed and conflicting words"
    );
}
