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

/// Lookup, World and a fight share one text of a note. A second window recovers it, and its
/// close writes it below the note's header.
#[test]
fn each_window_has_one_world_store() {
    use world::texts::{Place, STORES_MADE};
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("cache");
    let window = World::build(temp.path(), &cache, "world-store", Seed::Campaign).unwrap();
    let start = STORES_MADE.get();
    let mut app = window.app();
    app.restore();
    let campaign = app.campaigns.active_campaign().unwrap();
    let harbour = world::create_entry(&campaign, "Harbour", &world::WorldType::NPC).unwrap();
    let names = ["Pier", "Beacon", "Ferry", "Tide"];
    let ids =
        names.map(|name| world::create_entry(&campaign, name, &world::WorldType::NONE).unwrap());
    let index = lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
    let item = |id| &index.items[index.position(id).unwrap()];
    let path = |id| campaign.path.join(&item(id).entry.path);
    let read = |id| std::fs::read_to_string(path(id)).unwrap();
    let saved = read(harbour);
    let texts = app.lookup.reader.texts();
    texts.view(&campaign, item(harbour), Place::Lookup).unwrap();
    texts.edited(campaign.id, harbour, Place::Lookup, "From Lookup");
    let shown = |app: &Splat| {
        let hosts = [
            app.world_notes.texts(),
            app.world_page.reader.texts(),
            app.lookup.reader.texts(),
            app.encounters.world_texts(),
        ];
        hosts.map(|texts| {
            let edited = texts.unsaved_at(harbour, Place::Lookup);
            edited.then(|| texts.words_of(campaign.id, harbour).unwrap())
        })
    };
    let words = || std::array::from_fn(|_| Some("From Lookup".to_owned()));
    let ctx = StateContext::new();
    for _ in 0..2 {
        assert_eq!(shown(&app), words());
        app.route(&ctx);
        app.world_page.follow_campaign(campaign.id);
        app.begin_draw();
        let texts = app.world_notes.texts();
        texts.view(&campaign, item(harbour), Place::World).unwrap();
    }
    let mut other = window.app();
    assert_eq!(shown(&other), [const { None }; 4]);
    app.collect_drafts(&mut Default::default(), &ctx);
    app.recovery.campaign.as_mut().unwrap().save(None);
    other.restore();
    other.collect_drafts(&mut Default::default(), &ctx);
    assert_eq!(shown(&other), words());
    other.flush_for_close();
    assert_eq!(shown(&other), [const { None }; 4]);
    assert_eq!(STORES_MADE.get() - start, 2);
    let (header, _) = saved.split_once("## Appearance\n").unwrap();
    assert_eq!(read(harbour), format!("{header}From Lookup"));

    // A full disk stopped three notes. One still fails, another changed outside Splat.
    let [broken, changed, retry, pending] = ids;
    let texts = other.world_notes.texts().clone();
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
    failing.set(Some((path(broken), 28)));
    splat_campaign::file_batch::outside::write(path(changed), "# Beacon\nOutside").unwrap();
    texts.edited(campaign.id, pending, Place::World, "Low water");
    other.flush_for_close();
    failing.set(None);
    assert_eq!(
        ids.map(read),
        [
            "# Pier\n",
            "# Beacon\nOutside",
            "# Ferry\nHigh water",
            "# Tide\nLow water"
        ]
    );
    assert_eq!(
        ids.map(|id| other.world_note_unsaved(id)),
        [true, true, false, false]
    );
    for id in [broken, changed] {
        let kept = texts.words_of(campaign.id, id);
        assert_eq!(kept.as_deref(), Some("High water"));
    }
    let disk = texts.disk(campaign.id, changed);
    assert_eq!(disk.as_deref(), Some("# Beacon\nOutside"));
}
