//! Check the active D&D Beyond party against live data. Keep the cache in a temporary folder.
use splat_character::character::Cache;
use splat_content_ui::{auth, persistence::UserData};
use splat_party::{
    party, party_stream,
    party_sync::{client, fetch, fetch_roster},
    state_context::StateContext,
};
use std::time::Duration;

fn main() {
    if cfg!(feature = "test-support") {
        panic!("Run without test-support for a real event stream");
    }
    let dirs = directories::ProjectDirs::from("", "", "splat").unwrap();
    let config: UserData =
        serde_json::from_slice(&std::fs::read(dirs.config_dir().join("settings.json")).unwrap())
            .unwrap();
    let campaign = config
        .campaigns
        .iter()
        .find(|c| Some(c.id) == config.active_campaign_id)
        .expect("Select a campaign in Splat");
    let remote = campaign
        .dndbeyond_campaign_id
        .as_deref()
        .expect("Link the campaign to D&D Beyond");
    let local = campaign.id;
    let login = auth::Login::new(
        1,
        auth::connect_live(zeroize::Zeroizing::new(
            keyring::Entry::new("splat", "dndbeyond-session")
                .unwrap()
                .get_password()
                .unwrap(),
        ))
        .unwrap(),
    );
    let session = login.session().unwrap();
    let client = client().unwrap();
    let members = fetch_roster(&client, &session, remote).unwrap();
    assert!(!members.is_empty());
    let temp = tempfile::tempdir().unwrap();
    let cache = Cache::at(temp.path().to_owned());
    for m in &members {
        let record = fetch(&client, &session, &m.id, remote).unwrap();
        assert_eq!(
            record.stat("armor_class"),
            record.source.computed["armorClass"].as_i64()
        );
        assert_eq!(
            record.initial.hp,
            record.source.computed["hitPointInfo"]["current"]
                .as_i64()
                .unwrap()
        );
        for a in &record.character.skills {
            assert_eq!(
                record.stat(&a.stat),
                record.source.computed["skills"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["name"] == a.name)
                    .unwrap()["modifier"]
                    .as_i64()
            );
        }
        assert_eq!(
            record.character.attacks,
            record.source.computed["attacks"]
                .as_array()
                .unwrap()
                .clone()
        );
        assert!(record.entry().is_ok());
        for (page, _) in party::SHEET_PAGES {
            let _ = party::sheet_entries(&record, page);
        }
        cache.save(local, &record).unwrap();
    }
    cache
        .save_roster(
            local,
            remote,
            &members.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
        )
        .unwrap();
    assert_eq!(cache.load_all(local, remote).unwrap().len(), members.len());
    println!(
        "Verified supplied totals, attacks, schema entries and persistent cache for {} party members.",
        members.len()
    );
    let ctx = StateContext::new();
    let stream = party_stream::Stream::start(session, remote.into(), &ctx);
    match stream.rx.recv_timeout(Duration::from_secs(20)) {
        Ok(party_stream::Event::Open) => {
            println!("Official campaign WebSocket handshake succeeded. No character edit was sent.")
        }
        _ => panic!("The event stream did not connect."),
    }
}
