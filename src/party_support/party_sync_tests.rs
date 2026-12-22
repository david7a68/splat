use super::*;
#[test]
fn portraits_come_only_from_dnd_beyond_over_https() {
    assert_eq!(
        portrait_request("https://www.dndbeyond.com/avatars/1/2/a.jpeg?width=150&height=150")
            .as_deref(),
        Some(
            "https://www.dndbeyond.com/avatars/1/2/a.jpeg?width=512&height=512&fit=crop&quality=90"
        )
    );
    for url in [
        "http://www.dndbeyond.com/avatars/a.jpeg",
        "https://www.dndbeyond.com.evil.example/a.jpeg",
        "https://example.com/a.jpeg",
        "file:///etc/passwd",
        "not a url",
    ] {
        assert_eq!(portrait_request(url), None, "{url}");
    }
}
#[test]
fn roster_rejects_duplicate_and_invalid_ids() {
    assert!(
        roster(br#"{"status":"success","data":[]}"#)
            .unwrap()
            .is_empty()
    );
    assert!(
        roster(br#"{"status":"success","data":[{"id":1,"name":"A"},{"id":"1","name":"B"}]}"#)
            .is_err()
    );
    assert!(roster(br#"{"status":"success","data":[{"id":"../x","name":"A"}]}"#).is_err());
}
#[test]
fn queued_and_missing_computed_sheets_are_errors_not_empty_characters() {
    assert!(
        computed(br#"{"foundCharacters":[],"queuedIds":[12]}"#, 12)
            .unwrap_err()
            .message
            .contains("preparing")
    );
    assert!(computed(br#"{"foundCharacters":[],"notFoundIds":[12]}"#, 12).is_err());
    assert!(computed(br#"{"foundCharacters":[{"characterId":13}]}"#, 12).is_err());
}
#[test]
fn switching_campaign_closes_workers_and_discards_late_replies() {
    let mut reader = Reader::default();
    let ctx = StateContext::new();
    let id = Uuid::new_v4();
    reader.scope = Some(Scope {
        epoch: Some(1),
        local: id,
        remote: "12".into(),
        path: "/unused".into(),
    });
    reader.gate = Arc::new(Mutex::new(Gate::opened()));
    let gate = reader.gate.clone();
    let (tx, rx) = mpsc::channel();
    reader.pending = Some(rx);
    reader.sync(
        &ctx,
        Some(&Login::new(
            1,
            crate::auth::Credentials::for_test(INTERVAL, SAFETY_READ),
        )),
        Some((id, "13".into(), "/unused".into())),
        None,
        true,
    );
    assert!(!gate.lock().unwrap().open);
    assert!(
        tx.send(Event::Stored(Stored::Roster, Err("late".into())))
            .is_err()
    );
}
#[test]
fn a_delayed_roll_cannot_cross_sign_ins_on_the_same_campaign() {
    use crate::auth::Credentials;
    use crate::party_stream::{Event as Heard, Roll};
    let mut reader = Reader::default();
    let ctx = StateContext::new();
    let local = Uuid::new_v4();
    let sync = |reader: &mut Reader, login: &Login| {
        reader.sync(
            &ctx,
            Some(login),
            Some((local, "12".into(), "/unused".into())),
            None,
            true,
        );
    };
    let open = |reader: &mut Reader, epoch| {
        let login = Login::new(epoch, Credentials::for_test(INTERVAL, SAFETY_READ));
        sync(reader, &login);
        reader.wait_for_load();
        sync(reader, &login);
        let (tx, rx) = mpsc::channel();
        reader.stream.as_mut().unwrap().rx = rx;
        (login, tx)
    };
    let roll = |who: &str| {
        Heard::Roll(
            None,
            Roll {
                private: false,
                who: who.into(),
                label: "Check".into(),
                total: 12,
                detail: String::new(),
            },
        )
    };
    let (mut a, old) = open(&mut reader, 1);
    let _ = old.send(roll("A"));
    sync(&mut reader, &a);
    let mut pinned = live_rolls::Reading::default();
    pinned.rows(&reader.rolls, false);

    reader.inventory.simulate(&["Rope"]);
    reader.inventory.show();
    sync(&mut reader, &a);
    sync(&mut reader, &a);
    let rope = reader.inventory.stack(0).unwrap().clone();
    reader.inventory.review_stack(rope.clone(), &Ok(7));
    a.renew(Credentials::for_test(Duration::ZERO, Duration::ZERO));
    assert!(a.session().is_none());
    sync(&mut reader, &a);
    a.renew(Credentials::for_test(INTERVAL, SAFETY_READ));
    sync(&mut reader, &a);
    assert_eq!(
        reader.inventory.adjustment(),
        Some((&rope, 7)),
        "renewing the same login keeps the inventory visit"
    );
    drop(a);
    let (b, current) = open(&mut reader, 2);
    current.send(roll("B")).unwrap();
    sync(&mut reader, &b);
    let _ = old.send(roll("Late A"));
    sync(&mut reader, &b);
    let shown = pinned
        .rows(&reader.rolls, false)
        .iter()
        .map(|entry| &entry.report)
        .collect::<Vec<_>>();
    assert!(
        matches!(shown.as_slice(), [live_rolls::Report::Roll(r)] if r.who == "B"),
        "only B is on screen after A answers late: {shown:?}"
    );
}

#[test]
fn an_older_roster_batch_cannot_replace_a_corrected_sheet() {
    use crate::test_support::sheets::HEROES;
    let mut party = crate::party::Party::default();
    let (tx, rx) = mpsc::channel();
    party.reader.pending = Some(rx);
    let a = HEROES[0].snapshot().unwrap();
    let b = HEROES[1].snapshot().unwrap();
    let other = b.definition.splat_name.clone();
    party.reader.members = vec![Member::from(&a), Member::from(&b)];
    let mut corrected = a.clone();
    corrected.definition.splat_name = "Corrected".into();
    party
        .reader
        .sheets
        .insert(a.source.character_id.clone(), Arc::new(a.clone()));
    party.take_read(corrected.clone());
    let old = Member::from(&a);
    let cached = a.clone();
    for sheet in [a, b] {
        tx.send(Event::Sheet(
            sheet.source.character_id.clone(),
            Box::new(Ok(sheet)),
        ))
        .unwrap();
    }
    party.reader.poll();
    assert_eq!(
        [HEROES[0].id, HEROES[1].id].map(|id| (
            party.reader.member_name(id),
            party.sheet(id).unwrap().definition.splat_name.as_str()
        )),
        [("Corrected", "Corrected"), (other.as_str(), other.as_str())],
        "a delayed batch updates only the other sheet"
    );
    assert!(
        party.reader.online_ids.contains(HEROES[0].id),
        "a live correction counts for inventory access"
    );

    drop(tx);
    party.reader.poll();
    let (tx, rx) = mpsc::channel();
    party.reader.pending = Some(rx);
    party.take_read(corrected.clone());
    tx.send(Event::Roster(Ok(vec![old]))).unwrap();
    party.reader.poll();
    assert_eq!(
        (
            party.reader.member_name(HEROES[0].id),
            party.sheet(HEROES[1].id).is_some()
        ),
        ("Corrected", false),
        "a late roster updates membership but keeps the corrected row"
    );

    let mut loading = crate::party::Party::default();
    let (tx, rx) = mpsc::channel();
    loading.reader.pending = Some(rx);
    loading.take_read(corrected);
    tx.send(Event::Cache(Ok(vec![cached]))).unwrap();
    loading.reader.poll();
    assert_eq!(
        (
            loading.reader.member_name(HEROES[0].id),
            loading
                .sheet(HEROES[0].id)
                .unwrap()
                .definition
                .splat_name
                .as_str()
        ),
        ("Corrected", "Corrected"),
        "a late cache keeps the corrected row and sheet"
    );
}

#[test]
fn only_the_computer_with_the_turn_saves_automatic_reads() {
    let campaign = tempfile::tempdir().unwrap();
    let mut reader = Reader::default();
    let record = Arc::new(crate::test_support::sheets::sample_sheet());
    reader.scope = Some(Scope {
        epoch: Some(1),
        local: Uuid::new_v4(),
        remote: record.source.campaign_id.clone(),
        path: campaign.path().into(),
    });
    let saved = |root: &std::path::Path| {
        std::fs::read_dir(root.join("Characters/D&D Beyond")).map_or(0, |files| {
            files
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
                .count()
        })
    };
    let id = record.source.character_id.clone();
    let now = crate::hermetic::now();
    let turn = |device: u128, name: &str| crate::sheet_writer::Holder {
        device: Uuid::from_u128(device),
        name: name.into(),
        since: now - 120,
        until: now + 300,
    };
    // Another computer holds the turn. An out-of-date answer that says this computer
    // saves does not count: the save asks the note.
    crate::sheet_writer::hold(campaign.path(), &turn(7, "Desk"));
    reader.writer_elsewhere = None;
    reader.take_read(record.clone());
    assert_eq!(saved(campaign.path()), 0);
    assert_eq!(reader.writer_elsewhere.as_deref(), Some("Desk"));
    assert!(reader.sheet(&id).unwrap().same_sheet(&record));
    // A manual refresh may publish even while Desk holds the turn.
    let scope = reader.scope.clone().unwrap();
    reader.publish(&record, SheetRead::Refresh);
    assert_eq!(saved(campaign.path()), 1);
    let path = record.campaign_path(campaign.path());
    let first = std::fs::read_to_string(&path).unwrap();
    // With our turn, a new confirmation publishes. Never treat a local
    // edit as consent to replace, even on a manual refresh.
    let (device, _) = crate::hermetic::device();
    crate::sheet_writer::hold(campaign.path(), &turn(device.as_u128(), "This computer"));
    let mut source = record.source.clone();
    source.raw["removedHitPoints"] = 1.into();
    source.raw["temporaryHitPoints"] = 3.into();
    let confirmed = EntitySnapshot::from_beyond(
        source.raw,
        source.computed,
        &scope.remote,
        &id,
        source.raw_fetched_at + 1,
        source.fetched_at + 1,
    )
    .unwrap();
    reader.take_read(Arc::new(confirmed));
    let published = std::fs::read_to_string(&path).unwrap();
    assert_ne!(
        first, published,
        "the confirmed change must reach the campaign"
    );
    reader.take_read(record.clone());
    assert_eq!(
        reader.sheet(&id).unwrap().initial.temporary_hp,
        3,
        "a delayed reply cannot roll back the store"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        published,
        "or its published file"
    );
    let edited = format!("my own text\n{published}");
    assert!(matches!(
        splat_campaign::file_batch::write(&path, Some(published.as_bytes()), edited.as_bytes()),
        splat_campaign::file_batch::Written::Done(())
    ));
    reader.publish(&record, SheetRead::Refresh);
    assert!(reader.conflicts.contains_key(&id));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    assert_eq!(saved(campaign.path()), 1);
    assert_eq!(reader.writer_elsewhere, None);
}
#[test]
fn cached_sheets_wait_for_a_new_claim_and_ask_to_be_saved_after_it() {
    let campaign = tempfile::tempdir().unwrap();
    let record = crate::test_support::sheets::sample_sheet();
    let gate = Arc::new(Mutex::new(Gate::opened()));
    let (tx, rx) = mpsc::channel();
    // No note yet: this computer claims the turn, and the claim has not settled.
    let scope = Scope {
        epoch: None,
        local: Uuid::new_v4(),
        remote: record.source.campaign_id.clone(),
        path: campaign.path().into(),
    };
    save_cached([&record], &scope, &gate, &|event| tx.send(event).is_ok());
    drop(tx);
    let mut reader = Reader::default();
    reader.pending = Some(rx);
    reader.poll();
    assert!(reader.cache_saves_at.is_some());
    assert!(!campaign.path().join("Characters/D&D Beyond").exists());
    assert!(campaign.path().join(crate::sheet_writer::FILE).exists());
    // The turn settles with no disk cache. The accepted sheet still publishes.
    let now = crate::hermetic::now();
    crate::sheet_writer::hold(
        campaign.path(),
        &crate::sheet_writer::Holder {
            device: crate::hermetic::device().0,
            name: "Here".into(),
            since: now - 120,
            until: now + 300,
        },
    );
    let path = record.campaign_path(campaign.path());
    reader.scope = Some(scope);
    reader.gate = gate;
    reader.accept_live(Arc::new(record));
    reader.cache_saves_at = Some(Instant::now());
    reader.tick(None, &StateContext::new());
    reader.wait_for_load();
    reader.poll();
    assert!(path.is_file());
}
#[test]
fn a_closed_gate_stops_cached_saves_before_they_claim_or_write() {
    let campaign = tempfile::tempdir().unwrap();
    let record = crate::test_support::sheets::sample_sheet();
    let gate = Arc::new(Mutex::new(Gate::default()));
    let (tx, rx) = mpsc::channel();
    let scope = Scope {
        epoch: None,
        local: Uuid::new_v4(),
        remote: record.source.campaign_id.clone(),
        path: campaign.path().into(),
    };
    save_cached([&record], &scope, &gate, &|event| tx.send(event).is_ok());
    drop(tx);
    assert_eq!(rx.try_iter().count(), 0);
    assert!(!campaign.path().join(crate::sheet_writer::FILE).exists());
}
#[test]
fn a_change_to_any_member_is_read_twice_whichever_is_selected() {
    let mut reader = Reader::default();
    let member = |id: &str| Member {
        id: id.into(),
        name: id.into(),
        level: None,
    };
    reader.members = vec![member("12"), member("13"), member("14")];
    reader.selected = Some("12".into());
    reader.note_change("13");
    assert!(reader.refresh_requested);
    assert_eq!(reader.take_changed(), ["13"]);
    assert_eq!(reader.take_changed(), ["13"]);
    assert!(reader.take_changed().is_empty());
    let ctx = StateContext::new();
    let session = Session::for_test(INTERVAL, SAFETY_READ);
    reader.scope = Some(Scope {
        epoch: Some(1),
        local: Uuid::new_v4(),
        remote: "12".into(),
        path: "/unused".into(),
    });
    reader.on_page = true;
    reader.inventory.simulate(&["Rope"]);
    reader.inventory.show();
    reader.tick_inventory(&session, &ctx);
    reader.tick_inventory(&session, &ctx);
    assert_eq!(reader.inventory.count(), Some(1));
    reader.inventory.simulate(&["Rope", "Chalk"]);
    reader.note_change("*");
    reader.tick_inventory(&session, &ctx);
    reader.tick_inventory(&session, &ctx);
    assert_eq!(
        reader.inventory.count(),
        Some(2),
        "item sharing refreshes the open inventory"
    );
    assert_eq!(reader.take_changed(), ["12", "13", "14"]);
    // Someone new: the roster is read, and no sheet is owed yet.
    reader.take_changed();
    reader.note_change("99");
    assert!(reader.take_changed().is_empty());
}
#[test]
fn replacing_one_characters_sheet_keeps_the_other_characters_edits() {
    let mut reader = Reader::default();
    reader
        .conflicts
        .insert("12".into(), "/campaign/12.md".into());
    reader
        .conflicts
        .insert("13".into(), "/campaign/13.md".into());
    reader.force_read_character("12");
    reader.force_read_character("missing");
    assert_eq!(
        reader.force.iter().map(String::as_str).collect::<Vec<_>>(),
        ["12"]
    );
    assert!(reader.conflicts.contains_key("13"));

    reader.forcing = std::mem::take(&mut reader.force);
    reader.refresh_requested = false;
    reader.take(Event::RetryReplacement("12".into()));
    assert_eq!(
        reader.forced(),
        ["12"],
        "only the interrupted replacement needs a fresh read"
    );
    assert!(reader.wants_refresh(Instant::now()));
}

#[test]
fn a_warning_stays_until_the_same_thing_saves_and_force_reads_at_once() {
    let mut reader = Reader::default();
    reader.connection = live_rolls::Connection::Live;
    reader.last_check = Some(Instant::now());
    let path = PathBuf::from("/campaign/note.md");
    reader.take(Event::Copy(
        "12".into(),
        Err(CampaignCopyError::Conflict(path.clone())),
    ));
    reader.take(Event::Copy(
        "13".into(),
        Err(CampaignCopyError::Failed("Disk full".into())),
    ));
    reader.stored(Stored::Roster, Err("Roster unsaved".into()));
    assert_eq!(reader.conflicts.keys().collect::<Vec<_>>(), ["12"]);
    assert_eq!(reader.warnings.len(), 2);

    reader.next = Some(Instant::now() + Duration::from_secs(600));
    assert!(!reader.wants_refresh(Instant::now()));
    reader.force_read_character("12");
    assert!(reader.force_waiting());
    assert!(reader.wants_refresh(Instant::now()));
    assert_eq!(reader.force.iter().collect::<Vec<_>>(), ["12"]);

    reader.take(Event::Copy("12".into(), Ok(vec![path.clone()])));
    reader.take(Event::Copy("13".into(), Ok(Vec::new())));
    assert!(reader.conflicts.is_empty());
    assert_eq!(reader.archived.get("12"), Some(&path));
    assert_eq!(
        reader.warnings.keys().collect::<Vec<_>>(),
        [&Stored::Roster]
    );
    reader.stored(Stored::Roster, Ok(()));
    assert!(reader.warnings.is_empty());
}
#[test]
fn stream_driven_refresh_obeys_debounce_and_rate_limits() {
    let now = Instant::now();
    let mut reader = Reader::default();
    let session = Session::for_test(INTERVAL, SAFETY_READ);
    reader.scope = Some(Scope {
        epoch: Some(session.epoch()),
        local: Uuid::new_v4(),
        remote: "12".into(),
        path: "/unused".into(),
    });
    reader.connection = live_rolls::Connection::Live;
    reader.last_check = Some(now);
    assert!(!reader.wants_refresh(now + Duration::from_secs(15)));
    assert!(reader.wants_refresh(now + SAFETY_READ));
    reader.select("12".into());
    assert!(reader.wants_refresh(now));
    reader.next = Some(now + Duration::from_millis(750));
    assert!(!reader.wants_refresh(now));
    assert!(reader.wants_refresh(now + Duration::from_secs(1)));
    reader.cooldown = Some(now + Duration::from_secs(120));
    reader.next = None;
    assert!(!reader.wants_refresh(now + Duration::from_secs(60)));
    assert!(reader.wants_refresh(now + Duration::from_secs(120)));
    assert!(reader.refresh_wait().unwrap().starts_with("Retry in "));
    reader.refresh_by_hand(session.clone(), &StateContext::new());
    assert_eq!(
        reader.last_check,
        Some(now),
        "the retry delay also blocks manual reads"
    );
    reader.cooldown = None;
    assert_eq!(reader.refresh_wait(), None);
    reader.refresh_by_hand(
        Session::for_test_epoch(2, INTERVAL, SAFETY_READ),
        &StateContext::new(),
    );
    assert!(
        reader.refresh_requested,
        "another sign-in cannot take the read"
    );
    reader.refresh_by_hand(session, &StateContext::new());
    assert!(!reader.refresh_requested, "a new press starts the read");
    reader.connection = live_rolls::Connection::Interrupted;
    // The stream is down. Away from the page, a sheet waits for the safety read.
    reader.next = Some(now);
    reader.last_check = Some(now);
    assert!(!reader.wants_refresh(now + INTERVAL));
    assert!(reader.wants_refresh(now + SAFETY_READ));
    reader.on_page = true;
    assert!(reader.wants_refresh(now + INTERVAL));
}
