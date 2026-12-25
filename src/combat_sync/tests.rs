#![allow(
    clippy::field_reassign_with_default,
    reason = "a test sets the few private fields that its case is about"
)]
use super::*;
use reqwest::Method;
use serde_json::json;
use splat::character::EntitySnapshot;
use wire::*;
fn remote() -> Remote {
    Remote::from_raw(123,30,&json!({"id":123,"canEdit":true,"removedHitPoints":5,"temporaryHitPoints":3,"deathSaves":{"successCount":0,"failCount":0},"conditions":[{"id":11,"level":null}],"spellSlots":[{"level":1,"used":1},{"level":2,"used":2}],"pactMagic":[{"level":2,"used":1}],"actions":{"class":[{"id":8,"entityTypeId":9,"name":"Second Wind","limitedUse":{"numberUsed":1}}]},"classSpells":[{"spells":[{"id":20,"entityTypeId":21,"definition":{"id":999,"entityTypeId":998,"name":"Gift spell"},"limitedUse":{"numberUsed":0}}]}]})).unwrap()
}
/// Sync on, with `remote` just read and nothing edited.
fn synced(remote: &Remote) -> CombatSync {
    CombatSync {
        enabled: true,
        desired: remote.groups.clone(),
        remote: Some(remote.clone()),
        fresh: true,
        ..CombatSync::default()
    }
}
use crate::state_context::Slot;
pub(super) const NETWORK: Slot<Fake> = Slot::new("test-sheet");
pub(super) const REPLY: Slot<(Fake, mpsc::Sender<Reply>, Reply)> = Slot::new("test-reply");
pub(super) struct Fake {
    remote: Remote,
    writes: Vec<Mutation>,
    failure_after_apply: bool,
    refuses: Option<&'static str>,
    read_count: usize,
}
impl Fake {
    fn new(remote: Remote) -> Self {
        Self {
            remote,
            writes: Vec::new(),
            failure_after_apply: false,
            refuses: None,
            read_count: 0,
        }
    }
    fn new_bonus(&mut self, to: i64) {
        let bonus = &mut self.remote.groups.get_mut("hp_bonus").unwrap()["bonusHitPoints"];
        self.remote.max_hp += to - bonus.as_i64().unwrap();
        *bonus = to.into();
    }
}
impl Transport for Fake {
    fn read(&mut self) -> Result<Remote, String> {
        self.read_count += 1;
        if let Some(record) = self.remote.record.take() {
            let mut source = Arc::unwrap_or_clone(record).source;
            if let Some(hp) = self.remote.groups.get("hp") {
                source.raw["removedHitPoints"] = hp["removedHitPoints"].clone();
                source.raw["temporaryHitPoints"] = hp["temporaryHitPoints"].clone();
            }
            if let Some(death) = self.remote.groups.get("death") {
                source.raw["deathSaves"] = death.clone();
            }
            source.computed["hitPointInfo"]["maximum"] = self.remote.max_hp.into();
            let record = EntitySnapshot::from_beyond(
                source.raw,
                source.computed,
                &source.campaign_id,
                &source.character_id,
                source.raw_fetched_at,
                source.fetched_at,
            )?;
            self.remote.record = Some(record.into());
        }
        Ok(self.remote.clone())
    }
    fn write(&mut self, m: &Mutation) -> Result<(), String> {
        if self.refuses == Some(m.route.as_str()) {
            return Err("Refused".into());
        }
        self.writes.push(m.clone());
        let key = match m.route.as_str() {
            "/life/hp/damage-taken" => "hp".into(),
            "/life/death-saves" => "death".into(),
            "/spell/slots" => "slots".into(),
            "/spell/pact-magic" => "pact".into(),
            "/condition" => "conditions".into(),
            "/action/limited-use" => {
                format!("limited/{}/{}", m.body["entityTypeId"], m.body["id"])
            }
            "/character/inspiration" => "inspiration".into(),
            "/life/hp/bonus" => {
                self.new_bonus(m.expected["bonusHitPoints"].as_i64().unwrap());
                "hp_bonus".into()
            }
            "/inventory/item/quantity" | "/inventory/item/charge" => {
                format!("item/{}", m.body["id"])
            }
            "/creature/hp" => format!("creature/{}", m.body["id"]),
            route if route.starts_with("/inventory/currency/") => "currency".into(),
            // A sheet action changes what D&D Beyond's rules say. The fake takes only the modifier away.
            "/character/rest/short" | "/character/rest/long" | "/life/restore" => {
                if m.body["resetMaxHpModifier"] == true {
                    self.new_bonus(0);
                }
                return if self.failure_after_apply {
                    Err("Timeout after send".into())
                } else {
                    Ok(())
                };
            }
            _ => panic!("Unexpected route"),
        };
        self.remote.groups.insert(key, m.expected.clone());
        if self.failure_after_apply {
            Err("Timeout after send".into())
        } else {
            Ok(())
        }
    }
}
/// One exchange with this sheet. A refresh only reads it.
fn turn(sync: &mut CombatSync, wire: &mut Fake, refresh: bool) {
    if refresh {
        sync.check_now();
    }
    send(sync, wire);
    sync.poll_exchange();
}
fn send(sync: &mut CombatSync, wire: &mut Fake) {
    sync.dispatch(|request, _| {
        let (sender, receiver) = mpsc::channel();
        sender.send(request.send(wire)).unwrap();
        receiver
    });
}
/// The two values of each question.
fn asked(sync: &CombatSync) -> Vec<(String, String)> {
    let rows = sync.conflict_rows().into_iter();
    rows.map(|row| (row.splat, row.beyond)).collect()
}
#[test]
fn party_delivers_delayed_replies_to_their_own_sheets() {
    use crate::party::Party;
    use crate::party_sync::Member;
    use crate::test_support::sheets::{HEROES, REMOTE_CAMPAIGN};
    use splat_campaign::campaign::Campaign;
    use splat_campaign::party_hp::fixture::{Told, told};

    let folder = tempfile::tempdir().unwrap();
    let mut campaign = Campaign::local(uuid::Uuid::new_v4(), "Test", folder.path().to_owned());
    campaign.dndbeyond_campaign_id = Some(REMOTE_CAMPAIGN.into());
    let (a, b) = (HEROES[0].id, HEROES[1].id);
    for (first, last) in [(a, b), (b, a)] {
        let ctx = StateContext::new();
        let mut party = Party::default();
        let login =
            crate::auth::Login::new(1, crate::auth::Credentials::for_test(INTERVAL, INTERVAL));
        let tick = |party: &mut Party| party.sync(&ctx, Some(&campaign), Some(&login), true);
        tick(&mut party);
        party.reader.wait_for_load();
        tick(&mut party);
        let release = |id: &str| {
            let (wire, tx, outcome) = ctx.take(REPLY.with(id)).expect("a delayed reply");
            assert!(tx.send(outcome).is_ok(), "the original owner still listens");
            wire
        };
        for (hero, damage) in [(&HEROES[0], 5), (&HEROES[1], 14)] {
            let id = hero.id;
            let record = Arc::new(hero.snapshot().unwrap());
            let mut read = simulated_sheet(id.parse().unwrap(), 62, 2, true);
            read.record = Some(record.clone());
            party.reader.members.push(Member {
                id: id.into(),
                name: record.definition.splat_name.clone(),
                level: None,
            });
            party.reader.sheets.insert(id.into(), record);
            party.choose(id.to_owned());
            ctx.set(NETWORK.with((REMOTE_CAMPAIGN, id)), Fake::new(read));
            tick(&mut party);
            let wire = release(id);
            assert!(wire.writes.is_empty(), "the first exchange only reads");
            tick(&mut party);
            let owner = party.selected_owner().unwrap();
            let sync = party.editor_mut(owner).unwrap();
            assert_eq!(sync.scope.as_ref().unwrap().2, id);
            sync.set_group(
                "hp",
                json!({"removedHitPoints":damage,"temporaryHitPoints":0}),
            );
            ctx.set(NETWORK.with((REMOTE_CAMPAIGN, id)), wire);
            tick(&mut party);
        }
        party.choose(a.to_owned());
        // Switch both times before the normal write delay. Neither edit
        // has gone yet. The next pass must start both writes.
        std::thread::sleep(Duration::from_millis(500));
        tick(&mut party);
        assert!(party.combat_for(a).unwrap().busy() && party.combat_for(b).unwrap().busy());
        assert_eq!(party.pending_sheets().count(), 2);
        assert_eq!(
            party.combat().unwrap().values()["hp"]["removedHitPoints"],
            5
        );
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        // In the second run the checkpoint records Combat sync off.
        if first == b {
            party.sync_off.insert(campaign.id);
        }
        party.recover(&mut drafts);
        party.sync_off.remove(&campaign.id);
        party.request_combat_sync(false);
        assert_eq!(party.stopping.as_ref().unwrap().len(), 2);
        party.answer_stop(false);
        for id in [first, last] {
            let wire = release(id);
            let character = id.parse::<u64>().unwrap();
            let damage = if id == a { 5 } else { 14 };
            assert!(matches!(wire.writes.as_slice(), [write]
                if write.body["characterId"] == character
                    && write.body["removedHitPoints"] == damage));
            tick(&mut party);
            assert_eq!(party.selected_sheet(), Some(a));
            assert_eq!(party.pending_sheets().count(), usize::from(id == first));
            assert_eq!(party.sheet(id).unwrap().source.character_id, id);
            assert_eq!(
                party.sheet(id).unwrap().initial.hp,
                if id == a { 57 } else { 48 }
            );
            assert_eq!(
                party.combat().unwrap().values()["hp"]["removedHitPoints"],
                5
            );
            assert_eq!(party.sync_holds(id), None);
        }
        assert!(!party.unconfirmed());
        // A confirmed long rest, even after changing selection, replaces only
        // its own character's carried HP. An uncertain reply changes neither.
        let (mira, ash) = (
            party.sheet(a).unwrap().definition.splat_id,
            party.sheet(b).unwrap().definition.splat_id,
        );
        let after = [(mira, (4, 0)), (ash, (8, 1))];
        let tonight = [Told::fight(1, 1, "Bridge", &after)];
        party.set_story(told(&tonight, true));
        let owner = party.selected_owner().unwrap();
        let confirmed = first == a;
        let sync = party.editor_mut(owner).unwrap();
        let mut wire = Fake::new(sync.remote.clone().unwrap());
        wire.failure_after_apply = !confirmed;
        ctx.set(NETWORK.with((REMOTE_CAMPAIGN, a)), wire);
        sync.open_rest(true);
        sync.take_rest().unwrap();
        assert!(!tick(&mut party));
        party.choose(b.to_owned());
        let sent = release(a);
        assert!(matches!(sent.writes.as_slice(), [write] if write.route == "/character/rest/long"));
        assert_eq!(tick(&mut party), confirmed);
        let carry = party.set_story(told(&tonight, true));
        let hp = |member| carry.hp(member, None).unwrap().0;
        assert_eq!(hp(mira) == [Some(4), Some(0)], !confirmed);
        assert_eq!(hp(ash), [Some(8), Some(1)]);
        assert!(!tick(&mut party), "a reply changes starting HP only once");
        party.choose(a.to_owned());
        // Reopen the snapshot from before either reply. Both sheets still
        // have their old values. Even a writable sheet needs a decision.
        drafts.restart();
        party.recover(&mut drafts);
        for id in [a, b] {
            let remote = simulated_sheet(id.parse().unwrap(), 62, 2, id == a);
            ctx.set(NETWORK.with((REMOTE_CAMPAIGN, id)), Fake::new(remote));
        }
        if first == b {
            tick(&mut party);
            assert!(!party.combat_sync());
            for id in [a, b] {
                let sync = party.combat_for(id).unwrap();
                assert!(!sync.enabled && !sync.busy() && sync.pending_changes());
            }
            party.request_combat_sync(true);
        }
        tick(&mut party);
        for id in [last, first] {
            assert!(release(id).writes.is_empty());
            tick(&mut party);
            let sync = party.combat_for(id).unwrap();
            assert_eq!(sync.read_only(), id == b);
            assert_eq!(sync.conflict_keys(), ["hp"]);
            assert_eq!(
                sync.values()["hp"]["removedHitPoints"],
                if id == a { 5 } else { 14 }
            );
        }
        assert_eq!(party.pending_sheets().count(), 2);

        // Keep in Splat only. Whether the next read runs automatically
        // or by a refresh, permission alone cannot send the edit.
        party.choose(b.to_owned());
        let owner = party.selected_owner().unwrap();
        let sync = party.editor_mut(owner).unwrap();
        sync.keep_local("hp");
        assert_eq!(sync.state(), SyncState::ReadOnly);
        if first == b {
            sync.check_now();
        }
        assert!(party.can_discard(owner));
        party.choose(a.to_owned());
        let writable = simulated_sheet(b.parse().unwrap(), 62, 2, true);
        ctx.set(NETWORK.with((REMOTE_CAMPAIGN, b)), Fake::new(writable));
        tick(&mut party);
        let wire = release(b);
        assert!(wire.writes.is_empty(), "the DM chose to keep this locally");
        assert!(!party.can_discard(owner));
        tick(&mut party);
        assert_eq!(party.combat_for(b).unwrap().conflict_keys(), ["hp"]);
        party.choose(b.to_owned());
        party.editor_mut(owner).unwrap().keep_local("hp");
        ctx.set(NETWORK.with((REMOTE_CAMPAIGN, b)), wire);
        tick(&mut party);
        let wire = release(b);
        assert!(matches!(wire.writes.as_slice(), [write] if write.body["removedHitPoints"] == 14));
        tick(&mut party);
        assert!(!party.combat_for(b).unwrap().pending_changes());
        assert_eq!(party.combat_for(a).unwrap().conflict_keys(), ["hp"]);
    }
}

#[test]
fn reconnecting_keeps_an_edit_to_a_removed_resource_until_review() {
    let mut sync = CombatSync::default();
    sync.start();
    sync.accept_read(remote());
    let mut slots = sync.values()["slots"].clone();
    slots["level1"] = 2.into();
    sync.set_group("slots", slots.clone());
    sync.stop();
    sync.start();
    let mut sheet = remote();
    sheet.groups.remove("slots");
    sync.accept_read(sheet);
    assert_eq!(sync.conflict_keys(), ["slots"]);
    assert_eq!(sync.values()["slots"], slots);
    assert!(sync.conflict_rows()[0].keep_blocked.is_some());
    assert!(sync.unsent_only_here());
    sync.use_remote("slots");
    assert!(sync.conflict_keys().is_empty());
    assert!(!sync.unsent_only_here());
}
#[test]
fn hp_exchange_reads_before_sending_and_confirms_with_a_fresh_sheet() {
    /// Answers each read and each write in turn.
    struct Script<'a> {
        reads: std::slice::Iter<'a, &'a Remote>,
        reply: Result<(), &'static str>,
        writes: usize,
    }
    impl Transport for Script<'_> {
        fn read(&mut self) -> Result<Remote, String> {
            Ok((**self.reads.next().expect("an extra read")).clone())
        }
        fn write(&mut self, sent: &Mutation) -> Result<(), String> {
            self.writes += 1;
            assert_eq!(
                (&sent.method, sent.route.as_str()),
                (&Method::PUT, "/life/hp/damage-taken")
            );
            // The temporary HP that the DM left alone goes as the sheet has it.
            let body = json!({"characterId": 123, "removedHitPoints": 8, "temporaryHitPoints": 3});
            assert_eq!(sent.body, body);
            self.reply.map_err(str::to_owned)
        }
    }
    let last = remote();
    let with = |damage: i64, max_hp, can_edit| {
        let mut sheet = Remote {
            max_hp,
            can_edit,
            ..last.clone()
        };
        sheet.groups.get_mut("hp").unwrap()["removedHitPoints"] = damage.into();
        sheet
    };
    let (applied, external) = (with(8, last.max_hp, true), with(12, last.max_hp, true));
    let (denied, new_maximum) = (with(5, last.max_hp, false), with(5, 40, true));
    let (edit, none, free) = (&applied.groups, &last.groups, BTreeSet::new());
    let (known, timeout) = (Some(&last), Err("Timeout after send"));
    let count = Count::of(8, Some(last.max_hp));
    let counts = Counts::from([("hp".into(), [("removedHitPoints".into(), count)].into())]);
    let exchange =
        |baseline, target, blocked: &BTreeSet<String>, forced, reads: &[&Remote], reply| {
            let mut wire = Script {
                reads: reads.iter(),
                reply,
                writes: 0,
            };
            let got = exchange(&mut wire, baseline, (target, &counts), blocked, forced).unwrap();
            assert_eq!(wire.reads.len(), 0, "a read did not come");
            assert_eq!(got.remote.groups, reads.last().unwrap().groups);
            let blocked: BTreeSet<_> = got.blocked.into_keys().collect();
            (wire.writes, blocked)
        };
    for (name, baseline, target, forced, read) in [
        ("first sync", None, edit, false, &last),
        ("Refresh", known, edit, true, &last),
        ("regained permission", Some(&denied), edit, false, &last),
        ("inbound HP only", known, none, false, &external),
    ] {
        let only_read = exchange(baseline, target, &free, forced, &[read], Ok(()));
        assert_eq!(only_read, (0, BTreeSet::new()), "{name}");
    }
    for (name, reads, reply, writes, conflict) in [
        ("permission denied", &[&denied][..], Ok(()), 0, false),
        ("competing edit", &[&external], Ok(()), 0, true),
        ("changed maximum", &[&new_maximum], Ok(()), 0, true),
        ("already applied", &[&applied], Ok(()), 0, false),
        ("confirmed", &[&last, &applied], Ok(()), 1, false),
        ("lost, applied", &[&last, &applied], timeout, 1, false),
        ("lost, not applied", &[&last, &last], timeout, 1, true),
        ("answered, not applied", &[&last, &last], Ok(()), 1, true),
    ] {
        let (sent, blocked) = exchange(known, edit, &free, false, reads, reply);
        assert_eq!((sent, blocked.contains("hp")), (writes, conflict), "{name}");
        if writes == 1 && conflict {
            let again = exchange(known, edit, &blocked, false, &[&last], reply);
            assert_eq!(again.0, 0, "{name}: never sent a second time");
        }
    }

    // The maximum falls under the DM's number, and comes back. The number stays, and nothing goes.
    for (chosen, damage) in [(40, 0), (35, 5)] {
        let mut sync = synced(&with(10, 40, true));
        let hp = sync.editor().unwrap().life.remove(0);
        sync.step(&hp, chosen);
        for (max, refresh, splat, beyond) in [
            (30, chosen == 40, format!("{chosen}"), "20/30"),
            (40, false, format!("{chosen}/40"), "30/40"),
        ] {
            let mut wire = Fake::new(with(10, max, true));
            turn(&mut sync, &mut wire, refresh);
            let words = [splat, beyond.to_owned()].map(|hp| format!("{hp} HP, 3 temporary HP"));
            assert_eq!(asked(&sync), [words.into()], "{chosen} of {max}");
            assert!(wire.writes.is_empty());
        }
        sync.keep_local("hp");
        let mut wire = Fake::new(with(10, 40, true));
        turn(&mut sync, &mut wire, false);
        assert_eq!(wire.writes[0].body["removedHitPoints"], damage);
        assert!(!sync.pending_changes());
    }
    // The DM raises the maximum together with the HP. Splat's own write moves the limit.
    let mut wire = Fake::new(full_remote(true));
    let mut sync = synced(&wire.remote);
    let life = sync.editor().unwrap().life;
    for (label, more) in [("Current HP", 2), ("Maximum HP modifier", 5)] {
        let step = life.iter().find(|step| step.label == label).unwrap();
        sync.step(step, step.value + more);
    }
    turn(&mut sync, &mut wire, false);
    assert_eq!((wire.writes.len(), wire.remote.max_hp), (2, 35));
    assert!(asked(&sync).is_empty() && !sync.pending_changes());
    // The DM changes the HP while the new maximum is on its way, from 25 of 30. The HP that are
    // gone stay gone, also when the DM wants the old maximum again. Splat asks only when another
    // person changed the HP.
    let part = |sync: &CombatSync, label: &str| {
        let mut life = sync.editor().unwrap().life.into_iter();
        life.find(|step| step.label == label).unwrap()
    };
    for (hp, theirs, back, most) in [
        (29, None, false, Some(35)),
        (25, None, false, Some(35)),
        (30, Some(("removedHitPoints", 12)), false, None),
        (30, Some(("temporaryHitPoints", 4)), false, None),
        (29, None, true, Some(30)),
    ] {
        let asks = most.is_none();
        let mut wire = Fake::new(full_remote(true));
        wire.remote.groups.get_mut("hp").unwrap()["removedHitPoints"] = 5.into();
        let mut sync = synced(&wire.remote);
        if let Some((field, value)) = theirs {
            wire.remote.groups.get_mut("hp").unwrap()[field] = value.into();
        }
        let bonus = part(&sync, "Maximum HP modifier");
        sync.step(&bonus, 5);
        send(&mut sync, &mut wire);
        for hp in [26, hp] {
            let life = part(&sync, "Current HP");
            sync.step(&life, hp);
        }
        if back {
            sync.step(&bonus, 0);
        }
        sync.poll_exchange();
        let case = format!("{hp} HP, {theirs:?}, back {back}: {:?}", asked(&sync));
        assert_eq!(sync.blocked.contains_key("hp"), asks, "{case}");
        turn(&mut sync, &mut wire, false);
        let sent = wire
            .writes
            .iter()
            .filter(|sent| sent.route.ends_with("taken"));
        assert_eq!(sent.count(), usize::from(!asks && hp != 25), "{case}");
        let gone = &wire.remote.groups["hp"]["removedHitPoints"];
        let same = most == Some(wire.remote.max_hp) && *gone == json!(30 - hp);
        assert!(asks || (same && !sync.pending_changes()), "{case}");
    }
}
#[test]
fn conditions_use_real_ids_level_and_total_hp_with_separate_delete() {
    let r = remote();
    let target = json!({"4":2,"12":null});
    let changes = mutations(&r, "conditions", &target).unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].method, Method::DELETE);
    assert_eq!(changes[0].body, json!({"characterId":123,"id":11}));
    let exhaustion = changes.iter().find(|m| m.body["id"] == 4).unwrap();
    assert_eq!(
        exhaustion.body,
        json!({"characterId":123,"id":4,"level":2,"totalHp":30})
    );
    assert_eq!(changes.last().unwrap().expected, target);
    // The writes go in one order whatever order the target's fields are in.
    let bodies = |changes: Vec<Mutation>| changes.into_iter().map(|m| m.body).collect::<Vec<_>>();
    assert_eq!(
        bodies(mutations(&r, "conditions", &json!({"12":null,"4":2})).unwrap()),
        bodies(changes)
    );
    // JSON field order does not affect the mutation.
    assert!(mutations(&r, "death", &json!({"failCount": 1, "successCount": 0})).is_ok());
    assert!(mutations(&r, "conditions", &json!({"4":7})).is_err());
}
#[test]
fn slot_pools_and_resource_mapping_ids_stay_separate() {
    let r = remote();
    assert_eq!(r.groups["slots"]["level2"], 2);
    assert_eq!(r.groups["pact"]["level2"], 1);
    assert!(r.groups.contains_key("limited/21/20"));
    assert!(!r.groups.contains_key("limited/998/999"));
    let mut desired = r.groups.clone();
    desired.get_mut("slots").unwrap()["level1"] = 2.into();
    desired.get_mut("pact").unwrap()["level2"] = 2.into();
    desired.get_mut("limited/21/20").unwrap()["uses"] = 1.into();
    let values = (&desired, &Counts::new());
    let mut fake = Fake::new(r.clone());
    assert!(
        exchange(&mut fake, Some(&r), values, &BTreeSet::new(), false)
            .unwrap()
            .blocked
            .is_empty()
    );
    assert!(
        fake.writes
            .iter()
            .any(|m| m.route == "/spell/slots" && m.body["level2"] == 2 && m.body["level9"] == 0)
    );
    assert!(fake.writes.iter().any(|m| m.route == "/action/limited-use"
        && m.body["id"] == 20
        && m.body["entityTypeId"] == 21));
    // D&D Beyond refuses one value: the others still go, and only that one needs review.
    let mut fake = Fake::new(r.clone());
    fake.refuses = Some("/action/limited-use");
    let sent = exchange(&mut fake, Some(&r), values, &BTreeSet::new(), false).unwrap();
    assert_eq!(sent.blocked.keys().collect::<Vec<_>>(), ["limited/21/20"]);
    assert_eq!(fake.writes.len(), 2);

    // The DM sets what is left, and the sheet can get another limit before the value goes. A
    // draft from before this version knows only what is spent.
    let key = "limited/21/20";
    let of = |most: Option<i64>| {
        let mut read = r.clone();
        read.limits.extend(most.map(|most| (key.to_owned(), most)));
        read
    };
    for (before, after, chosen, restart, question, goes) in [
        (Some(3), Some(3), 1, "", None, Some(2)),
        (
            Some(3),
            Some(4),
            1,
            "",
            Some(("1 left", "4 of 4 left")),
            Some(3),
        ),
        (
            Some(4),
            Some(2),
            3,
            "",
            Some(("3 left", "2 of 2 left")),
            None,
        ),
        (Some(3), None, 1, "", Some(("1 left", "0 spent")), Some(2)),
        (
            None,
            Some(4),
            2,
            "",
            Some(("2 spent", "4 of 4 left")),
            Some(2),
        ),
        (None, None, 2, "", None, Some(2)),
        (
            Some(3),
            Some(3),
            1,
            "draft",
            Some(("1 of 3 left", "3 of 3 left")),
            Some(2),
        ),
        (
            Some(3),
            Some(4),
            1,
            "draft",
            Some(("1 left", "4 of 4 left")),
            Some(3),
        ),
        (
            Some(3),
            Some(4),
            1,
            "old draft",
            Some(("2 spent", "4 of 4 left")),
            Some(2),
        ),
    ] {
        for refresh in [false, true] {
            let case = format!("{chosen}: {before:?}, {after:?}, {restart}, refresh {refresh}");
            let mut sync = synced(&of(before));
            let sections = sync.editor().unwrap().sections;
            let mut steps = sections.iter().flat_map(|section| &section.things[0].1);
            sync.step(steps.find(|step| step.key == key).unwrap(), chosen);
            if !restart.is_empty() {
                let mut draft = serde_json::to_value(sync.sheet_edits()).unwrap();
                if restart == "old draft" {
                    draft.as_object_mut().unwrap().remove("counts").unwrap();
                }
                sync = CombatSync::default();
                sync.start();
                sync.restore_edits(serde_json::from_value(draft).unwrap());
            }
            let mut wire = Fake::new(of(after));
            turn(&mut sync, &mut wire, refresh);
            let words = question.map(|(splat, beyond)| (splat.to_owned(), beyond.to_owned()));
            assert_eq!(asked(&sync), Vec::from_iter(words), "{case}");
            if question.is_some() {
                assert!(wire.writes.is_empty(), "{case}");
                sync.keep_local(key);
            }
            turn(&mut sync, &mut wire, false);
            let went = wire.writes.iter().map(|write| write.body["uses"].as_i64());
            assert_eq!(
                went.collect::<Vec<_>>(),
                Vec::from_iter(goes.map(Some)),
                "{case}"
            );
            assert!(!sync.pending_changes(), "{case}");
        }
    }

    // The question names each slot level that the answer settles: one that the player changed, and
    // one that the DM set against another limit, also when it comes to the same count.
    let slots = |pools: [(i64, i64); 2]| {
        let mut read = r.clone();
        let mut record = crate::test_support::sheets::HEROES[0].snapshot().unwrap();
        for (level, (max, spent)) in (1..).zip(pools) {
            let name = format!("spell_slots_{level}");
            let pool = serde_json::from_value(json!({"name": name, "max": max})).unwrap();
            record.definition.splat_resources.insert(name, pool);
            read.groups.get_mut("slots").unwrap()[format!("level{level}")] = spent.into();
        }
        read.record = Some(record.into());
        read
    };
    let mut sync = synced(&slots([(4, 1), (3, 1)]));
    let level = sync.editor().unwrap().sections[0].things[0].1[1].clone();
    sync.step(&level, 3);
    sync.accept_read(slots([(4, 0), (2, 0)]));
    let sides = [
        "Level 1: 3 of 4 left, Level 2: 3 left",
        "Level 1: 4 of 4 left, Level 2: 2 of 2 left",
    ];
    assert_eq!(asked(&sync), [sides.map(str::to_owned).into()]);

    // Discard takes each level back, so the review names each one, also after its Undo.
    let level = sync.editor().unwrap().sections[0].things[0].1[0].clone();
    sync.step(&level, 2);
    let edited = "Spell slots: Level 1: 2 of 4 left, Level 2: 3 left";
    assert_eq!(sync.unsent_lines().unwrap(), [edited]);
    sync.stop();
    let edits = sync.sheet_edits().unwrap();
    sync.discard_edits();
    assert_eq!(sync.unsent_lines(), None);
    sync.restore_edits(edits);
    let lines = sync.unsent_lines().unwrap();
    assert!(
        lines.len() == 1 && lines[0].starts_with(edited),
        "{lines:?}"
    );
}
#[test]
fn null_counters_are_zero_but_missing_or_invalid_values_are_not_invented() {
    let read = |hp: Value| {
        let mut sheet = json!({"id": 1, "deathSaves": null});
        for key in ["removedHitPoints", "temporaryHitPoints"] {
            sheet[key] = hp.clone();
        }
        Remote::from_raw(1, 20, &sheet)
    };
    let zero = read(Value::Null).unwrap().groups;
    assert_eq!(
        zero["hp"],
        json!({"removedHitPoints": 0, "temporaryHitPoints": 0})
    );
    assert_eq!(zero["death"], json!({"successCount": 0, "failCount": 0}));
    let missing = Remote::from_raw(1, 20, &json!({"id": 1})).unwrap();
    assert!(!missing.groups.contains_key("hp"));
    assert!(read((-1).into()).is_err());

    // One strange value stops its own group and names it. The other groups stay.
    for (key, name, change) in [
        (
            "slots",
            "Spell slots",
            json!({"spellSlots": [{"level": 1}, {"level": 2, "used": 1}]}),
        ),
        (
            "pact",
            "Pact slots",
            json!({"pactMagic": [{"level": 2, "used": null}]}),
        ),
        (
            "conditions",
            "Conditions",
            json!({"conditions": [{"id": 11, "level": null}, {"id": 99, "level": null}]}),
        ),
        (
            "conditions",
            "Conditions",
            json!({"conditions": [{"id": 4, "level": null}]}),
        ),
        ("inspiration", "Inspiration", json!({"inspiration": "yes"})),
        ("currency", "Coins", json!({"currencies": {"gp": 3}})),
        (
            "item/8",
            "Wand",
            json!({"inventory": [{"id": 8, "quantity": null, "definition": {"name": "Wand"}}]}),
        ),
    ] {
        let mut sync = CombatSync::default();
        sync.start();
        let mut sheet = full_sheet(true);
        sheet["spellSlots"] = json!([{"level": 1, "used": 0}, {"level": 2, "used": 1}]);
        sheet["pactMagic"] = json!([{"level": 2, "used": 1}]);
        sheet["conditions"] = json!([]);
        sync.simulate_sheet(123, 30, &sheet);
        assert!(sync.values().contains_key(key) && sync.editor().unwrap().unread.is_none());
        sheet
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        sync.simulate_sheet(123, 30, &sheet);
        assert!(
            !sync.values().contains_key(key) && sync.values().contains_key("hp"),
            "{key}"
        );
        let words = sync.editor().unwrap().unread.unwrap();
        assert!(words.ends_with(&format!(": {name}.")), "{words}");
        let target = json!({"level1": 0});
        assert!(mutations(sync.remote.as_ref().unwrap(), key, &target).is_err());
        assert_eq!(sync.edit_blocker(key), Some(UNREAD), "{key}");
    }
    // An unsent change stays, but the DM cannot add to what Splat cannot write.
    let mut sync = synced(&remote());
    sync.set(&editor::Field::Condition(12, ""), 1);
    let mut sheet = full_sheet(true);
    sheet["conditions"] = json!([{"id": 99}]);
    sync.simulate_sheet(123, 30, &sheet);
    let kept = sync.values().clone();
    assert!(kept["conditions"].get("12").is_some());
    sync.set(&editor::Field::Condition(11, ""), 1);
    assert_eq!(sync.edit_blocker("conditions"), Some(UNREAD));
    assert_eq!(sync.values(), &kept);
}
#[test]
fn a_restarted_sheet_owns_only_its_new_reply() {
    for late in [false, true] {
        let ctx = StateContext::new();
        let mut sync = CombatSync::default();
        sync.keeps_all_unsent = true;
        sync.start();
        let session = Session::for_test(INTERVAL, INTERVAL);
        let tick = |sync: &mut CombatSync| sync.tick(&ctx, Some(session.clone()), "7", "123");
        let send = |sync: &mut CombatSync, wire| {
            ctx.set(NETWORK.with(("7", "123")), wire);
            sync.next = None;
            tick(sync);
            ctx.take(REPLY.with("123")).expect("a new request")
        };
        let (wire, tx, first) = send(&mut sync, Fake::new(remote()));
        tx.send(first).unwrap();
        tick(&mut sync);
        let hp = |damage| json!({"removedHitPoints":damage,"temporaryHitPoints":3});
        sync.set_group("hp", hp(8));
        let (wire, old, reply) = send(&mut sync, wire);
        sync.set_group("hp", hp(5));
        sync.start();
        let (wire, new, fresh) = send(&mut sync, wire);
        let delayed = || {
            let _ = old.send(reply);
        };
        if late {
            new.send(fresh).unwrap();
            tick(&mut sync);
            delayed();
        } else {
            delayed();
            tick(&mut sync);
            new.send(fresh).unwrap();
        }
        tick(&mut sync);
        assert_eq!(
            (
                &sync.values()["hp"],
                sync.conflict_keys(),
                wire.writes.len()
            ),
            (&hp(5), vec!["hp".to_owned()], 1),
            "only the first edit went, the correction awaits review (late={late})"
        );
    }
}
#[test]
fn response_keeps_newer_edits_and_does_not_conflict_with_own_write() {
    let mut confirmed = remote();
    let mut sync = synced(&confirmed);
    let hp = |spent| json!({"removedHitPoints": spent, "temporaryHitPoints": 0});
    confirmed.groups.insert("hp".into(), hp(5));
    let sent = confirmed.groups.clone();
    sync.desired.insert("hp".into(), hp(8));
    sync.accept(
        Outcome {
            remote: confirmed,
            ..Outcome::default()
        },
        &sent,
    );
    assert_eq!(sync.desired["hp"], hp(8));
    assert!(sync.blocked.is_empty() && sync.dirty());
}
#[test]
fn a_read_with_nothing_to_send_does_not_hold_a_close_and_a_write_does() {
    let old = remote();
    for (lost_reply, restart) in [(false, true), (true, true), (true, false)] {
        let mut sync = synced(&old);
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(sync.busy() && !sync.unconfirmed());
        let mut sent = old.groups.clone();
        sent.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
        sent.get_mut("slots").unwrap()["level1"] = 2.into();
        sync.desired = sent.clone();
        sync.check_now();
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(!sync.writing(), "a refresh cannot send edits");
        let asks = unfinished(std::iter::once(("Mira".into(), &sync)));
        assert_eq!(asks.unwrap(), [unsent("Mira")]);
        sync.blocked = ["hp", "slots"]
            .map(|key| (key.to_owned(), "Conflict".into()))
            .into();
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(!sync.writing(), "blocked groups cannot go");
        sync.blocked.clear();
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(sync.writing(), "this request can send edits");
        assert_eq!(sync.progress(), Some("Sending changes…"));
        sync.desired = old.groups.clone();
        assert!(sync.unconfirmed(), "the DM's change is on its way");
        // Both values were stepped back while the write was on its way. The
        // earlier values reached the sheet before the fresh read.
        if lost_reply {
            // The fake transport dropped its sender after dispatch.
            sync.poll_exchange();
            assert_eq!(
                sync.conflict_keys(),
                ["hp", "slots"],
                "a failed read-back keeps both corrections"
            );
            assert!(sync.blocks_close(), "both values still need a fresh read");
            assert!(
                sync.conflict_rows()
                    .iter()
                    .all(|r| r.busy.is_some() && r.keep_blocked.is_some())
            );
        }
        if restart {
            sync.stop();
            sync.start();
        }
        let mut fresh = old.clone();
        fresh.groups = sent;
        sync.accept_read(fresh);
        assert_eq!(sync.conflict_keys(), ["hp", "slots"]);
        assert_eq!(sync.values()["hp"], old.groups["hp"]);
        assert_eq!(sync.values()["slots"], old.groups["slots"]);
    }
}
#[test]
fn a_new_session_keeps_what_was_last_matched() {
    let mut sync = synced(&remote());
    let matched = remote().groups;
    sync.enter_scope((2, "1".into(), "123".into()));
    assert_eq!(sync.state(), SyncState::FirstRead);
    sync.accept_read(remote());
    assert_eq!(sync.take_matched(), Some(matched.clone()));
    // Started again, then a new session: what was matched still stands.
    sync.remote = Some(remote());
    sync.fresh = true;
    sync.start();
    sync.enter_scope((3, "1".into(), "123".into()));
    sync.accept_read(remote());
    assert_eq!(sync.take_matched(), Some(matched));
}
#[test]
fn refresh_preserves_unsent_edits_and_blocks_external_conflicts() {
    let mut read = remote();
    let mut sync = synced(&read);
    sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
    let sent = sync.desired.clone();
    for (damage, conflict) in [(5, false), (12, true)] {
        read.groups.get_mut("hp").unwrap()["removedHitPoints"] = damage.into();
        sync.accept(
            Outcome {
                remote: read.clone(),
                ..Outcome::default()
            },
            &sent,
        );
        assert_eq!(sync.desired, sent);
        assert_eq!(sync.blocked.contains_key("hp"), conflict);
    }
    sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
    sync.desired.get_mut("hp").unwrap()["temporaryHitPoints"] = 5.into();
    let row = &sync.conflict_rows()[0];
    assert_eq!(row.beyond, "18/30 HP, 3 temporary HP");
    assert_eq!(row.splat, "18/30 HP, 5 temporary HP");
    let mut sheet = full_remote(true);
    sheet.limits.insert("limited/1/2".into(), 3);
    for (key, value, words) in [
        (
            "slots",
            json!({"level1": 1, "level2": 3}),
            "Level 2: 3 spent",
        ),
        ("limited/1/2", json!({"uses": 1}), "2 of 3 left"),
        (
            "item/8",
            json!({"quantity": 1, "charges": 3}),
            "Quantity 1, charges 4 of 7 left",
        ),
    ] {
        let other = json!({"level1": 1, "level2": 0});
        let sides = (Some(&value), Some(&other));
        let [shown, _] = describe_change(&sheet, key, sides, &Counts::new());
        assert_eq!(shown, words, "{key}");
    }
}
fn full_remote(can_edit: bool) -> Remote {
    Remote::from_raw(123, 30, &full_sheet(can_edit)).unwrap()
}
fn full_sheet(can_edit: bool) -> Value {
    json!({
        "id": 123, "canEdit": can_edit, "removedHitPoints": 30, "temporaryHitPoints": 0,
        "inspiration": null, "bonusHitPoints": null,
        "currencies": {"cp": 1, "sp": 2, "ep": 0, "gp": 40, "pp": null},
        "inventory": [
            {"id": 7, "quantity": 20, "definition": {"name": "Arrows"}},
            {"id": 8, "quantity": 1, "limitedUse": {"maxUses": 7, "numberUsed": 2}, "definition": {"name": "Wand of Magic Missiles"}}
        ],
        "creatures": [{"id": 9, "name": "", "removedHitPoints": 3, "temporaryHitPoints": null, "definition": {"name": "Wolf", "averageHitPoints": 11}}],
        "classes": [
            {"id": 50, "level": 3, "hitDiceUsed": 1, "definition": {"name": "Fighter", "hitDice": 10}},
            {"id": 51, "level": 2, "hitDiceUsed": null, "definition": {"name": "Wizard", "hitDice": 6}}
        ]
    })
}
#[test]
fn inspiration_bonus_purse_items_companions_and_hit_dice_are_read_with_their_identities() {
    let r = full_remote(true);
    assert_eq!(r.groups["inspiration"], json!({"inspiration": false}));
    assert_eq!(r.groups["hp_bonus"], json!({"bonusHitPoints": 0}));
    assert_eq!(
        r.groups["currency"],
        json!({"pp": 0, "gp": 40, "ep": 0, "sp": 2, "cp": 1})
    );
    assert_eq!(r.groups["item/7"], json!({"id": 7, "quantity": 20}));
    assert_eq!(
        r.groups["item/8"],
        json!({"id": 8, "quantity": 1, "charges": 2})
    );
    assert_eq!(r.limits["item/8"], 7);
    assert_eq!(r.labels["item/8"], "Wand of Magic Missiles");
    assert_eq!(
        r.groups["creature/9"],
        json!({"id": 9, "removedHitPoints": 3, "temporaryHitPoints": 0})
    );
    // A companion with no name of its own has its creature's name.
    assert_eq!(r.labels["creature/9"], "Wolf");
    assert_eq!(r.limits["creature/9"], 11);
    assert_eq!(r.hit_dice.len(), 2);
    assert_eq!(
        (r.hit_dice[0].class, r.hit_dice[0].used, r.hit_dice[0].die),
        (50, 1, 10)
    );
    assert_eq!(r.hit_dice[1].used, 0);
    // A sheet without these fields has no such groups, and so offers no controls.
    let bare = remote();
    for key in ["inspiration", "hp_bonus", "currency"] {
        assert!(!bare.groups.contains_key(key));
    }
}
#[test]
fn new_groups_write_exact_payloads_and_read_back_each_change() {
    let old = full_remote(true);
    let mut desired = old.groups.clone();
    desired.insert("inspiration".into(), json!({"inspiration": true}));
    desired.insert("hp_bonus".into(), json!({"bonusHitPoints": -5}));
    desired.get_mut("currency").unwrap()["gp"] = 35.into();
    desired.get_mut("currency").unwrap()["pp"] = 1.into();
    desired.insert(
        "item/8".into(),
        json!({"id": 8, "quantity": 2, "charges": 3}),
    );
    desired.insert(
        "creature/9".into(),
        json!({"id": 9, "removedHitPoints": 11, "temporaryHitPoints": 4}),
    );
    let mut fake = Fake::new(old.clone());
    let out = exchange(
        &mut fake,
        Some(&old),
        (&desired, &Counts::new()),
        &BTreeSet::new(),
        false,
    )
    .unwrap();
    assert!(out.blocked.is_empty(), "{:?}", out.blocked);
    assert_eq!(out.remote.groups, desired);
    let coin = |amount: i64| json!({"amount": amount, "destinationEntityId": 123, "destinationEntityTypeId": CHARACTER_ENTITY_TYPE});
    let grit = json!({"id": 9, "removedHitPoints": 11, "temporaryHitPoints": 4});
    let sent = [
        ("/creature/hp", grit),
        ("/inventory/currency/gold", coin(35)),
        ("/inventory/currency/platinum", coin(1)),
        ("/life/hp/bonus", json!({"bonusHitPoints": -5})),
        ("/character/inspiration", json!({"inspiration": true})),
        ("/inventory/item/charge", json!({"id": 8, "charges": 3})),
        ("/inventory/item/quantity", json!({"id": 8, "quantity": 2})),
    ];
    assert_eq!(fake.writes.len(), sent.len());
    // Each write is read back before the next.
    assert_eq!(fake.read_count, 1 + sent.len());
    for (write, (route, mut body)) in fake.writes.iter().zip(sent) {
        body["characterId"] = 123.into();
        assert_eq!((write.route.as_str(), &write.body), (route, &body));
    }
}
#[test]
fn new_groups_refuse_values_the_sheet_cannot_hold() {
    let r = full_remote(true);
    // The sheet works maximums out itself, so the stat block's numbers are not limits.
    let item =
        |id: u64, quantity, charges| json!({"id": id, "quantity": quantity, "charges": charges});
    let hurt = json!({"id": 9, "removedHitPoints": 12, "temporaryHitPoints": 0});
    let owed = json!({"pp": 0, "gp": -1, "ep": 0, "sp": 2, "cp": 1});
    for (key, value, fits) in [
        ("item/8", item(8, 0, 2), false),
        ("item/8", item(99, 1, 2), false),
        ("item/8", item(8, 1, 8), true),
        ("creature/9", hurt, true),
        ("hp_bonus", json!({"bonusHitPoints": 1000}), false),
        ("inspiration", json!({"inspiration": 1}), false),
        ("currency", owed, false),
    ] {
        assert_eq!(mutations(&r, key, &value).is_ok(), fits, "{key} {value}");
    }
}
#[test]
fn rests_and_restore_send_once_with_the_sheets_own_values() {
    let r = full_remote(true);
    let short = SheetAction::ShortRest {
        hit_dice: BTreeMap::from([(50, 2), (51, 1)]),
        rejected: BTreeMap::new(),
        reset_max_hp_bonus: false,
    };
    // A confirmed action from an earlier account or link is no
    // confirmation for a different party, even for the same character.
    let session = Session::for_test(INTERVAL, INTERVAL);
    for connection in [(2, "7"), (session.epoch(), "8")] {
        let sending = send_once(
            session.clone(),
            "7".into(),
            "123".into(),
            short.clone(),
            StateContext::new().waker(),
        );
        sending.simulate_answer(SentOnce {
            taken: Ok(()),
            record: None,
        });
        assert!(
            sending.answer(Some(connection)).unwrap().taken.is_err(),
            "a rest cannot follow the sign-in or campaign link"
        );
    }
    // One write and a fresh read. A sheet that says no gets no write.
    let send = |remote: &Remote, action: &SheetAction, lost| {
        let mut fake = Fake::new(remote.clone());
        fake.failure_after_apply = lost;
        let taken = sent_once(act(&mut fake, action)).taken;
        let sent = fake.writes.pop();
        assert!(fake.writes.is_empty(), "never sent again");
        assert_eq!(fake.read_count, 1 + usize::from(sent.is_some()));
        (taken, sent)
    };
    let (taken, w) = send(&r, &short, false);
    let w = w.unwrap();
    assert_eq!(taken, Ok(()));
    assert_eq!(
        (w.method.clone(), w.route.as_str()),
        (Method::POST, "/character/rest/short")
    );
    // Hit dice used are absolute: what the sheet had plus what the DM spends.
    assert_eq!(
        w.body,
        json!({"characterId": 123, "classHitDiceUsed": {"50": 3, "51": 1}, "resetMaxHpModifier": false})
    );
    let too_many = SheetAction::ShortRest {
        hit_dice: BTreeMap::from([(50, 3)]),
        rejected: BTreeMap::new(),
        reset_max_hp_bonus: false,
    };
    assert!(matches!(send(&r, &too_many, false), (Err(_), None)));

    // Restore to life goes only while the new read still shows 0 HP.
    let restore = SheetAction::RestoreLife { full: false };
    let mut alive = r.clone();
    alive.groups.get_mut("hp").unwrap()["removedHitPoints"] = 10.into();
    let (taken, sent) = send(&alive, &restore, false);
    assert!(sent.is_none() && taken.unwrap_err().contains("no longer at 0 HP"));
    let w = send(&r, &restore, false).1.unwrap();
    assert_eq!(
        (&w.method, w.route.as_str()),
        (&Method::PUT, "/life/restore")
    );
    assert_eq!(
        w.body,
        json!({"characterId": 123, "totalHp": 30, "restoreType": 2})
    );

    let long = SheetAction::LongRest {
        reset_max_hp_bonus: true,
        reduce_exhaustion: true,
    };
    let (taken, w) = send(&r, &long, false);
    let w = w.unwrap();
    assert_eq!((taken, w.route.as_str()), (Ok(()), "/character/rest/long"));
    assert_eq!(
        w.body,
        json!({"characterId": 123, "resetMaxHpModifier": true, "adjustConditionLevel": true})
    );
    let (taken, sent) = send(&full_remote(false), &long, false);
    assert!(sent.is_none() && taken.unwrap_err().contains("cannot edit"));
    let (taken, sent) = send(&r, &long, true);
    assert!(sent.is_some() && taken.unwrap_err().contains("Check the sheet"));
}
#[test]
fn a_rest_waits_for_unsent_changes_and_conflicts_and_goes_only_once() {
    let r = full_remote(true);
    let mut sync = synced(&r);
    let long = SheetAction::LongRest {
        reset_max_hp_bonus: false,
        reduce_exhaustion: true,
    };
    sync.desired
        .insert("inspiration".into(), json!({"inspiration": true}));
    assert!(sync.request(long.clone()).is_err());
    sync.desired = r.groups.clone();
    sync.blocked.insert("hp".into(), "conflict".into());
    assert!(sync.request(long.clone()).is_err());
    sync.blocked.clear();
    assert!(sync.request(long.clone()).is_ok());
    // One is queued, so another waits.
    assert!(sync.request(long).is_err());
    let asks = unfinished(std::iter::once(("Mira".into(), &sync)));
    assert_eq!(asks.unwrap(), ["Mira: the long rest has not gone."]);
    // Stopping sync drops a rest that has not gone, and the panel says so.
    sync.stop();
    assert!(matches!(sync.action, ActionState::Idle));
    assert_eq!(
        sync.notice,
        Some(Err(
            "Sync stopped. The long rest did not go to D&D Beyond.".into()
        )),
        "a dropped rest has its words"
    );
    // A rest on its way when sync stops has an unknown result, and the panel says so.
    sync.dispatch(|_, _| mpsc::channel().1);
    sync.action = ActionState::Sent("long rest");
    let asks = unfinished(std::iter::once(("Mira".into(), &sync)));
    assert_eq!(asks.unwrap(), ["Mira: the long rest is on its way."]);
    sync.stop();
    assert!(matches!(&sync.notice, Some(Err(words)) if words.contains("Check the sheet")));
    sync.start();
    assert!(!sync.awaiting_action(), "restarting never repeats the rest");
}
/// A creature at 0 stays at 0 under another maximum of Splat. Above 0 the HP that are gone stay gone,
/// and they come back whole when a lower maximum goes away. The fight reads these values, so the death
/// saves stay with the 0. A heal on D&D Beyond itself (act 5) is not held at 0. One that comes between
/// a higher maximum and the 0 of Splat (act 6) is a question. Under a lower one Splat has no 0 to write.
#[test]
fn a_new_maximum_leaves_a_creature_at_zero_and_keeps_the_hp_that_are_gone() {
    let part = |sync: &CombatSync, label: &str| {
        let mut life = sync.editor().unwrap().life.into_iter();
        life.find(|step| step.label == label).unwrap()
    };
    let settle = |sync: &mut CombatSync, wire: &mut Fake, zero: bool, case: &str| {
        for _ in 0..4 {
            turn(sync, wire, false);
            assert_eq!(sync.at_zero_hp(), zero, "{case}");
        }
    };
    // What the DM adds to the maximum of 30, then the HP that are left of 4 set before and after it.
    for (steps, before, after) in [
        (&[5][..], (9, 35), (4, 35)),
        (&[-20], (0, 10), (4, 10)),
        (&[-20, 0], (4, 30), (24, 30)),
        (&[-4], (0, 26), (4, 26)),
        (&[-4, 0], (4, 30), (8, 30)),
        (&[-20, 5], (9, 35), (29, 35)),
    ] {
        let acts = [0, 4]
            .into_iter()
            .flat_map(|hp| (0..5).map(move |act| (hp, act)));
        for (hp, act) in acts.chain([(0, 5), (0, 6)]) {
            let case = format!("{hp} HP, maximum {steps:?}, act {act}");
            let mut sheet = full_sheet(true);
            sheet["removedHitPoints"] = 5.into();
            sheet["deathSaves"] = json!({"successCount": 1, "failCount": 2});
            let mut wire = Fake::new(Remote::from_raw(123, 30, &sheet).unwrap());
            let mut sync = synced(&wire.remote);
            let set = |sync: &mut CombatSync, hp: i64| {
                let life = part(sync, "Current HP");
                sync.step(&life, hp);
            };
            let mut healed = None;
            let mut heals = |wire: &mut Fake| {
                let gone = wire.remote.max_hp - 7;
                wire.remote.groups.get_mut("hp").unwrap()[GONE] = gone.into();
                healed = Some(gone);
            };
            if act == 0 || act > 4 {
                set(&mut sync, hp);
                turn(&mut sync, &mut wire, false);
                assert!(!sync.pending_changes(), "{case}");
            }
            let bonus = part(&sync, "Maximum HP modifier");
            for (at, to) in steps.iter().enumerate() {
                sync.step(&bonus, *to);
                if act == 1 && at == 0 {
                    set(&mut sync, hp);
                }
                if act == 5 && at == 0 {
                    heals(&mut wire);
                }
                send(&mut sync, &mut wire);
                if act == 2 && at == 0 {
                    set(&mut sync, hp);
                }
                sync.poll_exchange();
                if act == 3 && at == 0 {
                    set(&mut sync, hp);
                }
                if act == 6 && at == 0 {
                    heals(&mut wire);
                }
                // The other maximum comes before or after the sheet has the HP.
                if act == 4 && at == 0 {
                    set(&mut sync, hp);
                    turn(&mut sync, &mut wire, false);
                }
            }
            let (left, most) = if act < 3 { before } else { after };
            let left = match healed {
                Some(gone) => (most - gone).max(0),
                None if hp == 0 => 0,
                None => left,
            };
            if act == 6 && steps[0] > 0 {
                turn(&mut sync, &mut wire, true);
                let hp = |left| format!("{left}/{most} HP, 0 temporary HP");
                assert_eq!(asked(&sync), [(hp(0), hp(left))], "{case}");
                assert_eq!(wire.remote.groups["hp"][GONE].as_i64(), healed, "{case}");
                continue;
            }
            settle(&mut sync, &mut wire, left == 0, &case);
            assert!(asked(&sync).is_empty() && !sync.pending_changes(), "{case}");
            let gone = wire.remote.groups["hp"][GONE].as_i64().unwrap();
            let on_sheet = ((most - gone).max(0), wire.remote.max_hp);
            assert_eq!(on_sheet, (left, most), "{case}");
            let saves = json!({"successCount": 1, "failCount": 2});
            assert_eq!(wire.remote.groups["death"], saves, "{case}");
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Do {
    Hp(i64),
    Temporary(i64),
    Bonus(i64),
    /// `Send Splat’s value`
    Keep,
    /// The change goes, and the answer waits.
    Send,
    ShortRest,
    Restart,
    /// On D&D Beyond itself.
    TheirHp(i64),
    TheirTemporary(i64),
    TheirBonus(i64),
}
/// The number that the sheet has, and not only the HP that it comes to: a modifier can also go away on
/// D&D Beyond or with a rest. HP that changed there are no HP of the DM to bring back.
#[test]
fn the_sheet_keeps_the_hp_that_are_gone_under_a_lower_maximum() {
    use Do::*;
    let mut faults = Vec::new();
    // The HP that are gone of 30, and at the end the HP that are left, the maximum and what is gone.
    for (gone, acts, end) in [
        // A character at 0 stays there, whoever takes the modifier away.
        (30, &[Bonus(-20)][..], (0, 10, 30)),
        (30, &[Bonus(-20), TheirBonus(0)], (0, 30, 30)),
        (30, &[Bonus(-20), ShortRest], (0, 30, 30)),
        (30, &[Bonus(-20), Bonus(0)], (0, 30, 30)),
        (30, &[Bonus(-20), Bonus(5)], (0, 35, 35)),
        (30, &[Bonus(-20), Bonus(0), Bonus(5)], (0, 35, 35)),
        (30, &[Bonus(-20), Restart, Bonus(0)], (0, 30, 30)),
        (30, &[Bonus(-20), Restart, Bonus(0), Bonus(5)], (0, 35, 35)),
        (5, &[Hp(0), Bonus(-20), TheirBonus(0)], (0, 30, 30)),
        // Above 0 the HP come back.
        (18, &[Bonus(-20), TheirBonus(0)], (12, 30, 18)),
        (18, &[Bonus(-20), ShortRest], (12, 30, 18)),
        (18, &[Bonus(-20), Restart, Bonus(0)], (12, 30, 18)),
        (5, &[Hp(12), Bonus(-20), TheirBonus(0)], (12, 30, 18)),
        (10, &[Bonus(-20), Bonus(0)], (20, 30, 10)),
        // The sheet is at 0 already, with other HP than the DM sets now.
        (18, &[Bonus(-20), Send, Hp(4), Bonus(0)], (4, 30, 26)),
        (18, &[Bonus(-20), Send, Hp(0), Bonus(0)], (0, 30, 30)),
        // The HP changed on D&D Beyond.
        (18, &[Bonus(-20), TheirHp(0), Bonus(0)], (0, 30, 30)),
        (
            18,
            &[Bonus(-20), TheirHp(5), TheirHp(0), Bonus(0)],
            (0, 30, 30),
        ),
        (
            10,
            &[Bonus(-20), TheirHp(5), TheirHp(0), Bonus(0)],
            (0, 30, 30),
        ),
        (30, &[Bonus(-20), TheirHp(5), Bonus(0)], (25, 30, 5)),
        // The DM sends the 0 of Splat over a heal there. No more than 10 of 10 can go.
        (
            30,
            &[Bonus(-20), Temporary(4), TheirHp(5), Keep],
            (0, 10, 10),
        ),
        // The HP are the same on both sides, so they stay as they are.
        (
            30,
            &[
                Bonus(-20),
                Temporary(4),
                TheirTemporary(7),
                Keep,
                TheirBonus(0),
            ],
            (0, 30, 30),
        ),
        // The DM set other HP under the lower maximum.
        (18, &[Bonus(-20), Hp(3), Hp(0), Bonus(0)], (0, 30, 30)),
    ] {
        let mut sheet = full_sheet(true);
        sheet[GONE] = gone.into();
        let mut wire = Fake::new(Remote::from_raw(123, 30, &sheet).unwrap());
        let mut sync = synced(&wire.remote);
        sync.keeps_all_unsent = true;
        for (at, act) in acts.iter().enumerate() {
            let sets = |sync: &mut CombatSync, label: &str, to| {
                let mut life = sync.editor().unwrap().life.into_iter();
                let step = life.find(|step| step.label == label).unwrap();
                sync.step(&step, to);
            };
            match *act {
                Hp(left) => sets(&mut sync, "Current HP", left),
                Temporary(to) => sets(&mut sync, "Temporary HP", to),
                Keep => {
                    assert_eq!(asked(&sync).len(), 1, "{acts:?}");
                    sync.keep_local("hp");
                }
                Bonus(to) => sets(&mut sync, "Maximum HP modifier", to),
                Send => {}
                ShortRest => {
                    let rest = SheetAction::ShortRest {
                        hit_dice: BTreeMap::new(),
                        rejected: BTreeMap::new(),
                        reset_max_hp_bonus: true,
                    };
                    sync.request(rest).unwrap();
                }
                Restart => restart(&mut sync),
                TheirHp(left) => {
                    let gone = wire.remote.max_hp - left;
                    wire.remote.groups.get_mut("hp").unwrap()[GONE] = gone.into();
                }
                TheirTemporary(to) => {
                    let hp = wire.remote.groups.get_mut("hp").unwrap();
                    hp["temporaryHitPoints"] = to.into();
                }
                TheirBonus(to) => wire.new_bonus(to),
            }
            match acts.get(at + 1) {
                Some(Send) => send(&mut sync, &mut wire),
                // With the change before it, in one exchange.
                Some(Bonus(_)) if matches!(act, Hp(_)) && at == 0 => {}
                _ if matches!(act, Send | Temporary(_)) => {}
                _ => {
                    sync.poll_exchange();
                    (0..4).for_each(|_| turn(&mut sync, &mut wire, false));
                }
            }
        }
        let asks = asked(&sync);
        let gone_there = wire.remote.groups["hp"][GONE].as_i64().unwrap();
        let most = wire.remote.max_hp;
        let there = ((most - gone_there).max(0), most, gone_there);
        if there != end || !asks.is_empty() || sync.pending_changes() {
            faults.push(format!(
                "{gone} gone, {acts:?}: {there:?}, not {end:?}. Asks {asks:?}"
            ));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
/// Splat closes and starts again with its draft.
fn restart(sync: &mut CombatSync) {
    sync.stop();
    let draft = serde_json::to_string(&sync.sheet_edits()).unwrap();
    let draft: Option<SheetEdits> = serde_json::from_str(&draft).unwrap();
    *sync = CombatSync::for_party();
    sync.enabled = true;
    draft
        .into_iter()
        .for_each(|edits| sync.restore_edits(edits));
}
/// The HP that the DM chose, as they read it on the screen: `left` of `most`.
#[derive(Clone, Copy)]
struct Chosen {
    left: i64,
    most: i64,
    /// The DM only put back what the sheet had, or what was on its way.
    same: bool,
}
impl Chosen {
    /// The sheet can say that more is gone than there is. `now` is its maximum: under a lower one, one
    /// 0 is as another.
    fn is(self, gone: i64, now: i64) -> bool {
        let own = self.most - self.left;
        gone == own || (self.left == 0 && gone >= self.most) || own.min(gone) >= now
    }
}
/// The DM and another person change one sheet. The rule that each write must keep: Splat writes a
/// number only when the DM chose exactly that number, and only over a value that the DM saw.
struct Table {
    wire: Fake,
    /// What the other person does just before each of the next reads.
    between: Vec<Option<(u32, i64)>>,
    hp: Option<Chosen>,
    /// The last HP that the DM chose, or a 0 of the sheet. Splat keeps them under its own maximum.
    kept: Option<Chosen>,
    temporary: Option<i64>,
    bonus: Option<i64>,
    /// The values that the DM saw, or that Splat wrote, by group.
    seen: BTreeMap<String, [Value; 2]>,
    written: BTreeSet<String>,
    /// The HP that the sheet took, until the maximum of the DM is there too.
    taken: Option<Chosen>,
    others: bool,
    /// Another person changed the sheet, a reply was lost, or Splat stopped. Else it asks nothing.
    disturbed: bool,
    trace: Vec<String>,
    fault: Option<&'static str>,
}
impl Table {
    fn new() -> Self {
        let mut sheet = full_sheet(true);
        sheet["removedHitPoints"] = 5.into();
        Self {
            wire: Fake::new(Remote::from_raw(123, 30, &sheet).unwrap()),
            between: Vec::new(),
            hp: None,
            kept: None,
            temporary: None,
            bonus: None,
            seen: BTreeMap::new(),
            written: BTreeSet::new(),
            taken: None,
            others: false,
            disturbed: false,
            trace: Vec::new(),
            fault: None,
        }
    }
    fn must(&mut self, holds: bool, else_: &'static str) {
        self.fault = self.fault.or((!holds).then_some(else_));
    }
    fn value(sheet: &Remote, key: &str, field: &str) -> i64 {
        sheet.groups[key][field].as_i64().unwrap()
    }
    fn theirs(&mut self, (what, more): (u32, i64)) {
        self.trace.push(format!("another person: {what} {more}"));
        (self.others, self.disturbed) = (true, true);
        let sheet = &mut self.wire.remote;
        let (key, field, more) = match what {
            // Under a maximum of 10 the half of them is a 0.
            1 => ("hp", "removedHitPoints", more * 3),
            2 => ("hp", "temporaryHitPoints", more),
            3 => ("hp_bonus", "bonusHitPoints", more),
            _ => return sheet.max_hp += more - 4,
        };
        let was = Self::value(sheet, key, field);
        sheet.groups.get_mut(key).unwrap()[field] = more.into();
        if key == "hp_bonus" {
            sheet.max_hp += more - was;
        }
        if what == 1 {
            self.reads_hp();
        }
    }
    /// The HP are no choice of the DM now. A 0 stays.
    fn reads_hp(&mut self) {
        let (most, gone) = (
            self.wire.remote.max_hp,
            Self::value(&self.wire.remote, "hp", GONE),
        );
        self.kept = (gone >= most).then_some(Chosen {
            left: 0,
            most,
            same: true,
        });
    }
    /// The DM read the group and chose.
    fn saw(&mut self, sync: &CombatSync, key: &str) {
        let now = sync.sheet_value(key).unwrap().clone();
        let own = self
            .seen
            .get(key)
            .map_or(now.clone(), |[_, own]| own.clone());
        self.seen.insert(key.into(), [now, own]);
    }
    fn chooses(&mut self, sync: &mut CombatSync, what: u32, value: i64) {
        let (label, value) = match what {
            // A 0 as often as a number above it.
            1 => ("Current HP", (value - 5).max(0) * 6),
            2 => ("Temporary HP", value),
            _ => ("Maximum HP modifier", [0, 5, -20][value as usize % 3]),
        };
        let Some(editor) = sync.editor() else {
            return;
        };
        let mut life = editor.life.into_iter();
        let step = life.find(|step| step.label == label).unwrap();
        let (field, was) = (editor::Field::of(&step), step.value);
        sync.step(&step, value);
        let now = sync.value(&field).unwrap();
        if now == was {
            return;
        }
        self.trace.push(format!("the DM: {label} {was} to {now}"));
        self.saw(sync, &step.key);
        let sent = sync.pending.as_ref();
        let sent = sent.filter(|pending| pending.writes.contains(&step.key));
        let last = sent.map(|pending| &pending.sent[&step.key]);
        let last = last.or(sync.sheet_value(&step.key)).unwrap();
        let same = last.get(step.field) == sync.desired[&step.key].get(step.field);
        self.written.remove(&step.key);
        if sent.is_some_and(|pending| pending.sent[&step.key] == sync.desired[&step.key]) {
            self.written.insert(step.key.clone());
        }
        match what {
            1 => {
                let most = Self::most(&step);
                let left = now;
                (self.hp, self.taken) = (Some(Chosen { left, most, same }), None);
                self.kept = self.hp;
            }
            2 => self.temporary = (!same).then_some(now),
            _ => self.bonus = Some(now),
        }
    }
    /// `of 30`, beside the HP.
    fn most(step: &editor::Step) -> i64 {
        let note = step.note.as_ref().unwrap();
        note.strip_prefix("of ").unwrap().parse().unwrap()
    }
    fn answers(&mut self, sync: &mut CombatSync, keep: bool) {
        let mut questions = sync.conflict_rows().into_iter();
        let Some(row) = questions.find(|row| row.busy.is_none()) else {
            return;
        };
        let key = row.key.clone();
        self.trace.push(format!("the DM: keep {keep} for {key}"));
        if !keep {
            sync.use_remote(&key);
            match key.as_str() {
                "hp" => {
                    (self.hp, self.temporary, self.taken) = (None, None, None);
                    self.reads_hp();
                }
                _ => self.bonus = None,
            }
            return;
        }
        sync.keep_local(&key);
        self.saw(sync, &key);
        self.written.remove(&key);
        // The DM reads `29/35 HP, 0 temporary HP`, or `29 HP` against another maximum.
        let numbers = |words: &str| -> Vec<i64> {
            let parts = words.split([' ', '/']);
            parts.filter_map(crate::design::parse_signed).collect()
        };
        let own = numbers(&row.splat);
        if key == "hp" {
            let most = numbers(&row.beyond)[1];
            // No more can be left than the maximum.
            let left = own[0].min(most);
            self.hp = Some(Chosen {
                left,
                most,
                same: false,
            });
            self.kept = self.hp;
            self.temporary = own.last().copied();
        } else {
            self.bonus = own.first().copied();
        }
    }
    /// The answer to what Splat sent never comes.
    fn restarts(&mut self, sync: &mut CombatSync) {
        self.trace.push("Splat starts again".into());
        self.disturbed = true;
        restart(sync);
        if self.hp.is_none() {
            self.reads_hp();
        }
    }
    fn sends(&mut self, sync: &mut CombatSync, lost: bool) {
        let words = if lost { ", and the reply is lost" } else { "" };
        self.trace.push(format!("Splat sends{words}"));
        self.disturbed |= lost;
        sync.dispatch(|request, _| {
            let (sender, receiver) = mpsc::channel();
            let reply = request.send(self);
            let lost = lost.then(|| Err("No reply.".into()));
            sender.send(lost.unwrap_or(reply)).unwrap();
            receiver
        });
        // The sheet has the number that the DM sent, whoever typed it there.
        for (key, [_, own]) in &mut self.seen {
            let (sent, now) = (sync.desired.get(key), &self.wire.remote.groups[key]);
            if sent == Some(now) {
                own.clone_from(now);
            }
        }
    }
    /// After an answer of the sheet: each choice is there, or was there, or Splat asks.
    fn settled(&mut self, sync: &CombatSync) {
        if sync.error.is_some() {
            return self.trace.push("no answer comes".into());
        }
        self.trace.push("the answer comes".into());
        let quiet = self.disturbed || sync.blocked.is_empty();
        self.must(quiet, "a question about the DM's own changes");
        let sheet = sync.remote.as_ref().unwrap();
        let clean = |key: &str| {
            !sync.blocked.contains_key(key) && sync.desired.get(key) == sheet.groups.get(key)
        };
        let gone = Self::value(sheet, "hp", "removedHitPoints");
        // Both are 0 under this maximum, so Splat has taken the number of the sheet.
        let zero = |hp: &Chosen| (hp.most - hp.left).min(gone) >= sheet.max_hp;
        if sync.desired["hp"][GONE] == gone && !sync.blocked.contains_key("hp") {
            self.hp.take_if(|hp| zero(hp));
        }
        let is = |hp: Chosen| hp.same || hp.is(gone, sheet.max_hp);
        if clean("hp") {
            let there = self.written.contains("hp");
            let temporary = Self::value(sheet, "hp", "temporaryHitPoints");
            self.must(there || self.hp.is_none_or(is), "HP lost");
            let same = self.temporary.is_none_or(|own| own == temporary);
            self.must(there || same, "temporary HP lost");
            self.taken = self.hp.take().or(self.taken);
            self.temporary = None;
        }
        if clean("hp_bonus") {
            self.bonus = None;
            if clean("hp")
                && let Some(hp) = self.taken.take()
            {
                // A new maximum of the DM leaves the missing HP as it is, as on the sheet.
                self.must(self.others || is(hp), "wrong HP");
            }
        }
        let wire = &self.wire.remote;
        let read = sheet.groups == wire.groups && sheet.max_hp == wire.max_hp;
        if read && clean("hp") && clean("hp_bonus") {
            let left = (sheet.max_hp - gone).max(0);
            if self.others {
                // Another maximum from there can let a character stand up.
                self.kept = self.kept.filter(|hp| hp.left > 0 || left == 0);
            }
            let stays = |hp: Chosen| match hp.left {
                0 => left == 0,
                _ => hp.is(gone, sheet.max_hp),
            };
            self.must(self.kept.is_none_or(stays), "the kept HP lost");
            self.others = false;
            let life = sync.editor().unwrap().life;
            let shown = life.iter().find(|step| step.label == "Current HP").unwrap();
            let same = (shown.value, Self::most(shown)) == (left, sheet.max_hp);
            self.must(same, "the screen and the sheet differ");
        }
    }
}
impl Transport for Table {
    fn read(&mut self) -> Result<Remote, String> {
        if let Some(Some(act)) = self.between.pop() {
            self.theirs(act);
        }
        self.wire.read()
    }
    fn write(&mut self, m: &Mutation) -> Result<(), String> {
        self.trace.push(format!("Splat writes {}", m.expected));
        let hp = m.route == "/life/hp/damage-taken";
        let key = if hp { "hp" } else { "hp_bonus" };
        let new = |field: &str| m.expected[field].as_i64().unwrap();
        let sheet = &self.wire.remote;
        let mut news = true;
        let chosen = if hp {
            let gone = Self::value(sheet, key, "removedHitPoints");
            let temporary = Self::value(sheet, key, "temporaryHitPoints");
            let new_gone = new("removedHitPoints");
            let most = sheet.max_hp;
            let same = self.hp.is_none() && new("temporaryHitPoints") == temporary;
            news = !same || gone.min(new_gone) < most;
            let own = self
                .hp
                .or(self.kept)
                .is_some_and(|hp| hp.is(new_gone, most));
            (own || (self.hp.is_none() && new_gone == gone))
                && new("temporaryHitPoints") == self.temporary.unwrap_or(temporary)
        } else {
            Some(new("bonusHitPoints")) == self.bonus
        };
        let seen = self.seen[key].contains(&sheet.groups[key]);
        self.must(chosen, "nobody chose this number");
        self.must(news, "the sheet has a 0 already");
        self.must(seen, "the DM did not see the old number");
        self.seen.get_mut(key).unwrap()[1] = m.expected.clone();
        self.written.insert(key.into());
        self.wire.write(m)
    }
}
#[test]
fn splat_writes_only_the_hp_that_the_dm_chose() {
    let (mut asked, mut wrote) = (0, 0);
    let mut faults: BTreeMap<_, Vec<String>> = BTreeMap::new();
    for seed in 0..20_000 {
        let mut dice = splat_content::dice::Random::seeded(seed);
        let mut die = |sides| dice.die(sides).unwrap();
        let mut table = Table::new();
        let mut sync = synced(&table.wire.remote);
        sync.keeps_all_unsent = true;
        for _ in 0..14 {
            match die(9) {
                1..=3 => table.chooses(&mut sync, die(3), die(10).into()),
                4 => table.theirs((die(4), die(7).into())),
                5 | 6 if !sync.busy() => {
                    let mut act = || (die(4) == 1).then(|| (die(4), die(7).into()));
                    table.between = vec![act(), act(), act()];
                    sync.refresh_only = die(5) == 1;
                    table.sends(&mut sync, die(12) == 1);
                }
                7 if sync.busy() => {
                    sync.poll_exchange();
                    table.settled(&sync);
                    asked += usize::from(!sync.blocked.is_empty());
                }
                8 if !sync.busy() => table.answers(&mut sync, die(2) == 1),
                9 if die(6) == 1 => table.restarts(&mut sync),
                _ => {}
            }
            if let Some(fault) = table.fault {
                let shortest = faults.entry(fault).or_insert(table.trace.clone());
                if table.trace.len() < shortest.len() {
                    *shortest = table.trace;
                }
                break;
            }
        }
        wrote += table.wire.writes.len();
    }
    assert!(faults.is_empty(), "{faults:#?}");
    assert!(
        asked > 1000 && wrote > 1000,
        "{asked} questions, {wrote} writes"
    );
}
