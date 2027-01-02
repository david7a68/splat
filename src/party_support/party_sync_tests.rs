#![allow(
    clippy::field_reassign_with_default,
    reason = "a test sets the few private fields that its case is about"
)]
use super::*;
impl Reader {
    /// The party page is open on a linked campaign.
    pub(crate) fn link_for_test(&mut self, remote: &str) {
        self.on_page = true;
        self.scope = Some(scope(Some(1), remote, "/unused".as_ref()));
    }
}
fn scope(epoch: Option<u64>, remote: &str, path: &Path) -> Scope {
    Scope {
        epoch,
        local: Uuid::new_v4(),
        remote: remote.into(),
        path: path.into(),
    }
}
fn member(id: &str) -> Member {
    Member {
        id: id.into(),
        name: id.into(),
        level: None,
    }
}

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
fn a_wrong_reply_is_an_error_and_not_an_empty_party() {
    for (reply, good) in [
        (r#"{"status":"success","data":[]}"#, true),
        (
            r#"{"status":"success","data":[{"id":1,"name":"A"},{"id":"1","name":"B"}]}"#,
            false,
        ),
        (
            r#"{"status":"success","data":[{"id":"../x","name":"A"}]}"#,
            false,
        ),
    ] {
        assert_eq!(roster(reply.as_bytes()).is_ok(), good, "{reply}");
    }
    for reply in [
        r#"{"foundCharacters":[],"queuedIds":[12]}"#,
        r#"{"foundCharacters":[],"notFoundIds":[12]}"#,
        r#"{"foundCharacters":[{"characterId":13}]}"#,
    ] {
        assert!(computed(reply.as_bytes(), 12).is_err(), "{reply}");
    }
}
#[test]
fn switching_campaign_closes_workers_and_discards_late_replies() {
    let mut reader = Reader::default();
    let ctx = StateContext::new();
    reader.link_for_test("12");
    let id = reader.scope.as_ref().unwrap().local;
    let alive = Arc::downgrade(&reader.alive);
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
    assert_eq!(alive.strong_count(), 0);
    assert!(
        tx.send(Event::Roster(Ok(Vec::new()))).is_err(),
        "only the reader stores a roster, so a late one is not stored"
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

    // A new token for the same sign-in keeps the inventory and a count on its way.
    reader.inventory.simulate(&["Rope"]);
    reader.inventory.show();
    sync(&mut reader, &a);
    sync(&mut reader, &a);
    let rope = reader.inventory.stack(0).unwrap().clone();
    reader.inventory.set_count(&rope, 7);
    a.renew(Credentials::for_test(Duration::ZERO, Duration::ZERO));
    sync(&mut reader, &a);
    a.renew(Credentials::for_test(INTERVAL, SAFETY_READ));
    sync(&mut reader, &a);
    assert_eq!(reader.inventory.amount(&rope), 7);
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
    let old_roster = party.reader.members.clone();
    let mut corrected = a.clone();
    corrected.definition.splat_name = "Corrected".into();
    party
        .reader
        .sheets
        .insert(a.source.character_id.clone(), Arc::new(a.clone()));
    party.take_read(corrected.clone());
    let cached = a.clone();
    tx.send(Event::Roster(Ok(old_roster))).unwrap();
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
        "a read that started earlier updates only the other sheet, also in the same second"
    );
    assert!(
        party.reader.online_ids.contains(HEROES[0].id),
        "a live correction counts for inventory access"
    );

    // A late cache keeps the corrected row and sheet too.
    let mut loading = crate::party::Party::default();
    let (tx, rx) = mpsc::channel();
    loading.reader.pending = Some(rx);
    loading.take_read(corrected);
    tx.send(Event::Cache(Ok(vec![cached]))).unwrap();
    loading.reader.poll();
    let sheet = &loading.sheet(HEROES[0].id).unwrap().definition;
    assert_eq!(
        (loading.reader.member_name(HEROES[0].id), &*sheet.splat_name),
        ("Corrected", "Corrected")
    );

    // A late reply changes nothing, so the refresh that runs still brings its sheet.
    let old = HEROES[0].snapshot().unwrap();
    let (mut now, mut next) = (old.clone(), old.clone());
    now.source.raw_fetched_at += 1;
    next.source.raw_fetched_at += 2;
    next.definition.splat_name = "Next".into();
    let mut reader = Reader::default();
    reader.members = vec![Member::from(&old)];
    let sheet = |sheet| Event::Sheet(HEROES[0].id.into(), Box::new(Ok(sheet)));
    reader.take(sheet(now));
    let (_running, rx) = mpsc::channel();
    reader.pending = Some(rx);
    reader.take_read(Arc::new(old));
    reader.take(sheet(next));
    assert_eq!(reader.member_name(HEROES[0].id), "Next");
}

fn saving(scope: Scope) -> Reader {
    let mut reader = Reader::default();
    let alive = Arc::downgrade(&reader.alive);
    reader.saver = Some(Saver::start(scope.clone(), alive, &StateContext::new()));
    reader.scope = Some(scope);
    reader
}
#[test]
fn only_the_computer_with_the_turn_saves_automatic_reads() {
    let campaign = tempfile::tempdir().unwrap();
    let record = Arc::new(crate::test_support::sheets::sample_sheet());
    let mut reader = saving(scope(Some(1), &record.source.campaign_id, campaign.path()));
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
    reader.simulate_roster(vec![Member::from(&*record)]);
    reader.poll();
    reader.wait_for_load();
    let no_cache = "Test builds have no character cache.";
    assert_eq!(reader.warnings.remove(&Stored::Roster).unwrap(), no_cache);
    // Another computer holds the turn. An out-of-date answer that says this computer
    // saves does not count: the save asks the note.
    crate::sheet_writer::hold(campaign.path(), &turn(7, "Desk"));
    reader.writer_elsewhere = None;
    reader.take_read(record.clone());
    reader.wait_for_load();
    assert_eq!(saved(campaign.path()), 0);
    assert_eq!(reader.writer_elsewhere.as_deref(), Some("Desk"));
    assert!(reader.sheet(&id).unwrap().same_sheet(&record));
    // A manual refresh may publish even while Desk holds the turn.
    let refreshed = || Job::Sheet(record.clone(), SheetRead::Refresh);
    reader.save(refreshed());
    reader.wait_for_load();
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
        &record.source.campaign_id,
        &id,
        source.raw_fetched_at + 1,
        source.fetched_at + 1,
    )
    .unwrap();
    reader.take_read(Arc::new(confirmed));
    reader.wait_for_load();
    let published = std::fs::read_to_string(&path).unwrap();
    assert_ne!(
        first, published,
        "the confirmed change must reach the campaign"
    );
    reader.take_read(record.clone());
    reader.wait_for_load();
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
        Ok(())
    ));
    reader.save(refreshed());
    reader.wait_for_load();
    assert!(reader.conflicts.contains_key(&id));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    assert_eq!(saved(campaign.path()), 1);
    assert_eq!(reader.writer_elsewhere, None);
    // Replace takes the version that the message named, and keeps it as a copy.
    let sheet = |record: &Arc<EntitySnapshot>| {
        Event::Sheet(id.clone(), Box::new(Ok(EntitySnapshot::clone(record))))
    };
    let later = format!("more of my own text\n{edited}");
    let press = |reader: &mut Reader, edit: Option<&str>| {
        let shown = reader.conflicts[&id].files.clone();
        let before = std::fs::read(&path).unwrap();
        reader.replace_conflict(&id, &shown);
        if let Some(edit) = edit {
            splat_campaign::file_batch::write(&path, Some(&before), edit.as_bytes()).unwrap();
        }
        reader.take(sheet(&record));
        reader.wait_for_load();
    };
    reader.replace_conflict(&id, &[]);
    reader.take(sheet(&record));
    reader.wait_for_load();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    press(&mut reader, Some(&later));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), later);
    assert_eq!(reader.conflicts[&id].choice, Choice::AskAgain);
    assert!(reader.archived.is_empty());
    press(&mut reader, None);
    assert!(reader.conflicts.is_empty());
    let [kept] = &*reader.archived[&id] else {
        panic!("one copy: {:?}", reader.archived);
    };
    assert_eq!(std::fs::read_to_string(kept).unwrap(), later);
    let replaced = std::fs::read_to_string(&path).unwrap();
    assert!(!replaced.contains("my own text"), "{replaced}");
    // A campaign that closed gets no save that still waits.
    reader.alive = Arc::default();
    reader.save(refreshed());
    assert!(reader.saver.take().unwrap().events.recv().is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), replaced);
}
#[test]
fn cached_sheets_wait_for_a_new_claim_and_ask_to_be_saved_after_it() {
    let campaign = tempfile::tempdir().unwrap();
    let record = crate::test_support::sheets::sample_sheet();
    // No note yet: this computer claims the turn, and the claim has not settled.
    let mut reader = saving(scope(None, &record.source.campaign_id, campaign.path()));
    reader.take(Event::Cache(Ok(vec![record.clone()])));
    reader.wait_for_load();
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
    reader.cache_saves_at = Some(Instant::now());
    reader.tick(None, &StateContext::new());
    reader.wait_for_load();
    assert!(path.is_file());
}
#[test]
fn a_change_to_any_member_is_read_twice_whichever_is_selected() {
    let mut reader = Reader::default();
    reader.members = vec![member("12"), member("13"), member("14")];
    reader.fresh = Some("12".into());
    reader.note_change("13");
    assert_eq!(reader.due.len(), 2);
    let taken = |reader: &mut Reader| reader.take_changed().into_iter().collect::<Vec<_>>();
    assert_eq!(taken(&mut reader), ["13"]);
    reader.due.clear();
    assert_eq!(taken(&mut reader), ["13"]);
    assert!(taken(&mut reader).is_empty());
    let ctx = StateContext::new();
    let session = Session::for_test(INTERVAL, SAFETY_READ);
    reader.link_for_test("12");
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
    assert_eq!(taken(&mut reader), ["12", "13", "14"]);
    // Someone new: the roster is read, and no sheet is owed yet.
    reader.due.clear();
    taken(&mut reader);
    reader.note_change("99");
    assert!(taken(&mut reader).is_empty());
}
#[test]
fn a_warning_stays_until_the_same_thing_saves_and_a_replacement_reads_at_once() {
    let mut reader = Reader::default();
    reader.connection = live_rolls::Connection::Live;
    reader.last_check = Some(Instant::now());
    let edited = |name: &str, words: &str| Edited {
        path: Path::new("/campaign").join(name),
        print: splat_campaign::file_batch::Print::of(words.as_bytes()),
    };
    let files = [edited("Sheet.md", "Mine."), edited("Wand.md", "Mine.")];
    let conflict = |files: &[Edited]| Err(CampaignCopyError::Conflict(files.to_owned()));
    reader.take(Event::Copy("12".into(), conflict(&files)));
    reader.take(Event::Copy(
        "13".into(),
        Err(CampaignCopyError::Failed("Disk full".into())),
    ));
    reader.stored(Stored::Roster, Err("Roster unsaved".into()));
    assert_eq!(reader.conflicts.keys().collect::<Vec<_>>(), ["12"]);
    assert_eq!(reader.warnings.len(), 2);

    assert!(!reader.wants_refresh(Instant::now()));
    reader.replace_conflict("12", &files[..1]);
    assert!(!reader.wants_refresh(Instant::now()), "another question");
    reader.replace_conflict("12", &files);
    assert!(reader.wants_refresh(Instant::now()));
    reader.take(Event::Sheet("13".into(), Box::new(Err("Not read.".into()))));
    let replacing = |reader: &Reader| {
        let ids = reader.replacing().map(|(id, _)| id.clone());
        ids.collect::<Vec<_>>()
    };
    // A save that was already on its way finds the same edits. With one gone, Splat asks again.
    reader.take(Event::Copy("12".into(), conflict(&files)));
    assert_eq!(replacing(&reader), ["12"]);
    reader.take(Event::Copy("12".into(), conflict(&files[1..])));
    assert_eq!(reader.conflicts["12"].choice, Choice::AskAgain);
    reader.take(Event::Copy("12".into(), conflict(&files)));
    reader.replace_conflict("12", &files);

    // Another conflict asks for itself, and its question ends with its character.
    reader.take(Event::Copy("14".into(), conflict(&files)));
    assert_eq!(reader.conflicts["14"].choice, Choice::Ask);
    reader.replace_conflict("14", &files);
    reader.take(Event::Roster(Ok(vec![member("12"), member("13")])));
    assert_eq!(replacing(&reader), ["12"]);

    // A later edit or a failed save ends what the DM chose.
    let later = [edited("Sheet.md", "Mine."), edited("Wand.md", "Mine too.")];
    reader.take(Event::Copy("12".into(), conflict(&later)));
    assert_eq!(reader.conflicts["12"].choice, Choice::AskAgain);
    reader.replace_conflict("12", &later);
    let failed = CampaignCopyError::Failed("Disk full".into());
    reader.take(Event::Copy("12".into(), Err(failed)));
    assert_eq!(reader.conflicts["12"].choice, Choice::Ask);

    let kept = ["Sheet.md", "Wand.md"].map(|name| Path::new("/kept").join(name));
    for copies in [&kept[..1], &kept[..]] {
        reader.take(Event::Copy("12".into(), Ok(copies.to_owned())));
    }
    reader.take(Event::Copy("13".into(), Ok(Vec::new())));
    assert!(reader.conflicts.is_empty());
    assert_eq!(reader.archived["12"], kept);
    assert_eq!(reader.archived.len(), 1);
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
    reader.scope = Some(scope(Some(session.epoch()), "12", "/unused".as_ref()));
    reader.connection = live_rolls::Connection::Live;
    reader.last_check = Some(now);
    assert!(!reader.wants_refresh(now + Duration::from_secs(15)));
    assert!(reader.wants_refresh(now + SAFETY_READ));
    reader.keep_fresh("12".into());
    let now = Instant::now();
    assert!(reader.wants_refresh(now));
    reader.last_check = Some(now);
    reader.cooldown = Some(now + Duration::from_secs(120));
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
        !reader.due.is_empty(),
        "another sign-in cannot take the read"
    );
    reader.refresh_by_hand(session, &StateContext::new());
    assert!(reader.due.is_empty(), "a new press starts the read");
    reader.connection = live_rolls::Connection::Interrupted;
    // The stream is down. Away from the page, a sheet waits for the safety read.
    reader.last_check = Some(now);
    assert!(!reader.wants_refresh(now + INTERVAL));
    assert!(reader.wants_refresh(now + SAFETY_READ));
    reader.on_page = true;
    assert!(reader.wants_refresh(now + INTERVAL));
}
