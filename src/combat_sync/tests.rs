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
use crate::state_context::Slot;
pub(super) const NETWORK: Slot<Fake> = Slot::new("test-sheet");
pub(super) const REPLY: Slot<(Fake, mpsc::Sender<Reply>, Reply)> = Slot::new("test-reply");
pub(super) struct Fake {
    remote: Remote,
    writes: Vec<Mutation>,
    failure_after_apply: bool,
    read_count: usize,
}
impl Fake {
    fn new(remote: Remote) -> Self {
        Self {
            remote,
            writes: Vec::new(),
            failure_after_apply: false,
            read_count: 0,
        }
    }
}
/// For exchanges that must stop before sending any mutation, even a rejected one.
struct ReadsOnly(Fake);

impl ReadsOnly {
    fn new(remote: Remote) -> Self {
        Self(Fake::new(remote))
    }
}

impl Transport for ReadsOnly {
    fn read(&mut self) -> Result<Remote, String> {
        self.0.read()
    }

    fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
        panic!("unexpected write to {}", mutation.route)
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
            self.remote.attach(record);
        }
        Ok(self.remote.clone())
    }
    fn write(&mut self, m: &Mutation) -> Result<(), String> {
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
            "/life/hp/bonus" => "hp_bonus".into(),
            "/inventory/item/quantity" | "/inventory/item/charge" => {
                format!("item/{}", m.body["id"])
            }
            "/creature/hp" => format!("creature/{}", m.body["id"]),
            route if route.starts_with("/inventory/currency/") => "currency".into(),
            // A sheet action changes what D&D Beyond's rules say. The fake keeps the sheet.
            "/character/rest/short" | "/character/rest/long" | "/life/restore" => {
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
#[test]
fn party_delivers_delayed_replies_to_their_own_sheets() {
    use crate::party::Party;
    use crate::party_sync::Member;
    use crate::test_support::sheets::{HEROES, REMOTE_CAMPAIGN};
    use splat_campaign::campaign::Campaign;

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
        // A roster refresh can give two pending sheets the same new name.
        let mut roster = party.reader.members.clone();
        for member in &mut roster {
            member.name = "Ash".into();
        }
        party.reader.simulate_roster(roster);
        // Switch both times before the normal write delay. Neither edit
        // has gone yet. The next pass must start both writes.
        std::thread::sleep(Duration::from_millis(500));
        tick(&mut party);
        assert!(party.combat_for(a).unwrap().busy() && party.combat_for(b).unwrap().busy());
        assert_eq!(party.pending_sheets().count(), 2);
        for sheet in party.pending_sheets() {
            assert!(
                sheet.name.starts_with("Ash"),
                "review uses the refreshed name"
            );
            assert!(
                sheet.name.contains(&sheet.owner.character.to_string()),
                "distinguish namesakes"
            );
        }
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
        let review = party.stopping.as_ref().unwrap();
        assert_eq!(review.changes.len(), 2);
        assert_eq!(review.sent.len(), 2);
        assert!(review.queued.is_empty());
        for id in [a, b] {
            assert!(review.sent.iter().any(|line| line.contains(id)));
        }
        party.answer_stop(false);
        let mut corrected = party.sheet(a).unwrap().clone();
        corrected.definition.splat_name = "Ember".into();
        party.take_read(corrected);
        party.request_combat_sync(false);
        let review = party.stopping.as_ref().unwrap();
        assert!(
            review.changes.iter().any(|name| name == "Ember")
                && review.changes.iter().any(|name| name == "Ash"),
            "stopping sync uses the new sheet name without waiting for the roster"
        );
        party.answer_stop(false);
        for id in [first, last] {
            let wire = release(id);
            let character = id.parse::<u64>().unwrap();
            let damage = if id == a { 5 } else { 14 };
            assert!(matches!(wire.writes.as_slice(), [write]
                if write.body["characterId"] == character
                    && write.body["removedHitPoints"] == damage));
            tick(&mut party);
            assert_eq!(party.reader.selected.as_deref(), Some(a));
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
        let fight = uuid::Uuid::new_v4();
        let (mira, ash) = (
            party.sheet(a).unwrap().definition.splat_id,
            party.sheet(b).unwrap().definition.splat_id,
        );
        let mut tonight = crate::party::Tonight::new(0, false);
        tonight.after_fight(
            fight,
            "Bridge",
            BTreeMap::from([(mira, (4, 0)), (ash, (8, 1))]),
        );
        party.set_tonight(Some(tonight.clone()));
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
        let carry = party.set_tonight(Some(tonight)).unwrap();
        assert_eq!(carry.values.contains_key(&mira), !confirmed);
        assert_eq!(carry.values.get(&ash), Some(&(8, 1)));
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
        // or by Read now, permission alone cannot send the edit.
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
fn displayed_fractions_use_one_compact_form() {
    let hp = serde_json::json!({"removedHitPoints": 8, "temporaryHitPoints": 3});
    assert_eq!(describe("hp", Some(&hp), 62), "54/62 HP, 3 temporary HP");
    let before = serde_json::json!({"removedHitPoints": 0, "temporaryHitPoints": 3});
    assert_eq!(
        describe_change("hp", Some(&hp), Some(&before), 62),
        "54/62 HP, 3 temporary HP"
    );
}

#[test]
fn a_sheet_this_session_cannot_edit_keeps_the_runs_value_and_holds_nothing_up() {
    let mut read_only = remote();
    read_only.can_edit = false;
    let mut sync = CombatSync::default();
    sync.enabled = true;
    sync.remote = Some(read_only.clone());
    sync.fresh = true;
    sync.desired = read_only.groups.clone();
    sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
    assert!(sync.dirty());
    assert!(
        !sync.unconfirmed(),
        "nothing is on its way, so a close can go"
    );
    assert_eq!(sync.state(), SyncState::ReadOnly);
    // A read leaves it alone.
    let sent = sync.desired.clone();
    sync.accept(
        Outcome {
            remote: read_only.clone(),
            blocked: BTreeMap::new(),
        },
        &sent,
    );
    assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
    assert!(sync.blocked.is_empty());
    // The sheet changes too: the DM chooses, and can keep their value here.
    let mut changed = read_only;
    changed.groups.get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
    sync.accept(
        Outcome {
            remote: changed.clone(),
            blocked: BTreeMap::new(),
        },
        &sent,
    );
    assert_eq!(sync.state(), SyncState::Conflict);
    sync.keep_local("hp");
    sync.accept(
        Outcome {
            remote: changed,
            blocked: BTreeMap::new(),
        },
        &sent,
    );
    assert_eq!(sync.state(), SyncState::ReadOnly);
    assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
}
#[test]
fn unsent_values_stay_with_their_character() {
    let mut sync = CombatSync::default();
    sync.keeps_all_unsent = true;
    sync.enabled = true;
    sync.enter_scope((1, "1".into(), "123".into()));
    sync.remote = Some(remote());
    sync.fresh = true;
    sync.desired = remote().groups;
    sync.desired.get_mut("slots").unwrap()["level1"] = 9.into();
    sync.enter_scope((1, "1".into(), "456".into()));
    assert!(sync.desired.is_empty(), "these are the other character's");
    assert_eq!(sync.take_matched(), None);
}
#[test]
fn the_party_page_keeps_an_unsent_hp_change_across_a_restart() {
    for can_edit in [true, false] {
        let mut sync = CombatSync::default();
        sync.keeps_all_unsent = true;
        sync.enabled = true;
        sync.remote = Some(remote());
        sync.fresh = true;
        sync.desired = remote().groups;
        sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
        sync.stop();
        sync.start();
        let waiting = sync.pending_changes();
        let mut sheet = remote();
        sheet.can_edit = can_edit;
        sync.accept_read(sheet);
        assert_eq!(sync.conflict_keys(), ["hp"]);
        assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
        assert_eq!(
            (waiting, sync.pending_changes()),
            (true, true),
            "the edit needs review before the first read and after losing permission"
        );
        sync.use_remote("hp");
        assert!(!sync.pending_changes());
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
fn exact_hp_payload_preserves_untouched_damage_when_only_temp_hp_changes() {
    let r = remote();
    let mut desired = r.groups.clone();
    desired.get_mut("hp").unwrap()["temporaryHitPoints"] = 7.into();
    let mut fake = Fake::new(r.clone());
    let outcome = exchange(&mut fake, Some(&r), &desired, &BTreeSet::new(), false).unwrap();
    assert_eq!(
        fake.writes
            .iter()
            .map(|write| &write.body)
            .collect::<Vec<_>>(),
        [&json!({"characterId":123,"removedHitPoints":5,"temporaryHitPoints":7})]
    );
    assert_eq!(fake.read_count, 2);
    assert!(outcome.blocked.is_empty());
    assert_eq!(outcome.remote.groups["hp"], desired["hp"]);
}
#[test]
fn hp_exchange_reads_before_sending_and_confirms_with_a_fresh_sheet() {
    enum Call<'a> {
        Read(&'a Remote),
        Write(Result<(), &'static str>),
    }
    use Call::{Read, Write};

    struct TransportScript<'a> {
        case: &'a str,
        calls: std::slice::Iter<'a, Call<'a>>,
    }

    impl Transport for TransportScript<'_> {
        fn read(&mut self) -> Result<Remote, String> {
            let Some(Read(sheet)) = self.calls.next() else {
                panic!("{}: unexpected read", self.case);
            };
            Ok((**sheet).clone())
        }

        fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
            let Some(Write(answer)) = self.calls.next() else {
                panic!("{}: unexpected write", self.case);
            };
            assert_eq!(
                (&mutation.method, mutation.route.as_str(), &mutation.body),
                (
                    &Method::PUT,
                    "/life/hp/damage-taken",
                    &json!({"characterId": 123, "removedHitPoints": 8, "temporaryHitPoints": 3})
                ),
                "{}",
                self.case
            );
            (*answer).map_err(str::to_owned)
        }
    }

    let last = remote();
    let with_damage = |damage: i64| {
        let mut sheet = last.clone();
        sheet.groups.get_mut("hp").unwrap()["removedHitPoints"] = damage.into();
        sheet
    };
    let applied = with_damage(8);
    let external = with_damage(12);
    let saved_run = with_damage(30);
    let denied = Remote {
        can_edit: false,
        ..last.clone()
    };
    let new_maximum = Remote {
        max_hp: 40,
        ..last.clone()
    };
    let baseline = Some(&last);
    let desired = &applied.groups;
    let empty = BTreeSet::new();
    let clear: &[&str] = &[];
    let conflict: &[&str] = &["hp"];

    let check = |name: &str,
                 baseline,
                 target,
                 forced_read,
                 blocked: &BTreeSet<String>,
                 calls: &[Call<'_>],
                 (expected, new_conflicts): (&Remote, &[&str])| {
        let mut transport = TransportScript {
            case: name,
            calls: calls.iter(),
        };
        let result = exchange(&mut transport, baseline, target, blocked, forced_read)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let fresh = &result.remote;
        assert_eq!(
            (&fresh.groups, fresh.max_hp, fresh.can_edit),
            (&expected.groups, expected.max_hp, expected.can_edit),
            "{name}"
        );
        let conflicts: Vec<_> = result.blocked.keys().map(String::as_str).collect();
        assert_eq!(conflicts.as_slice(), new_conflicts, "{name}");
        assert_eq!(transport.calls.len(), 0, "{name}: missing call");
        result.blocked.into_keys().collect::<BTreeSet<_>>()
    };

    for (name, last_read, target, forced_read) in [
        ("first sync", None, &saved_run.groups, false),
        ("Read now", baseline, desired, true),
        ("regained permission", Some(&denied), desired, false),
    ] {
        check(
            name,
            last_read,
            target,
            forced_read,
            &empty,
            &[Read(&last)],
            (&last, clear),
        );
    }
    check(
        "inbound HP only",
        baseline,
        &last.groups,
        false,
        &empty,
        &[Read(&external)],
        (&external, clear),
    );
    for (name, fresh, conflicts) in [
        ("permission denied", &denied, clear),
        ("competing HP edit", &external, conflict),
        ("changed maximum HP", &new_maximum, conflict),
        ("HP already applied", &applied, clear),
    ] {
        check(
            name,
            baseline,
            desired,
            false,
            &empty,
            &[Read(fresh)],
            (fresh, conflicts),
        );
    }

    let timeout = Err("Timeout after send");
    for (name, reply, fresh, conflicts, recheck) in [
        ("confirmed write", Ok(()), &applied, clear, false),
        ("timeout after application", timeout, &applied, clear, true),
        (
            "timeout without application",
            timeout,
            &last,
            conflict,
            true,
        ),
        (
            "acknowledged but not applied",
            Ok(()),
            &last,
            conflict,
            true,
        ),
    ] {
        let blocked = check(
            name,
            baseline,
            desired,
            false,
            &empty,
            &[Read(&last), Write(reply), Read(fresh)],
            (fresh, conflicts),
        );
        if recheck {
            // Read again without sending the edit a second time.
            check(
                name,
                baseline,
                desired,
                false,
                &blocked,
                &[Read(fresh)],
                (fresh, clear),
            );
        }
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
    let mut fake = Fake::new(r.clone());
    assert!(
        exchange(&mut fake, Some(&r), &desired, &BTreeSet::new(), false)
            .unwrap()
            .blocked
            .is_empty()
    );
    assert_eq!(fake.writes.len(), 3);
    assert!(
        fake.writes
            .iter()
            .any(|m| m.route == "/spell/slots" && m.body["level2"] == 2 && m.body["level9"] == 0)
    );
    assert!(fake.writes.iter().any(|m| m.route == "/action/limited-use"
        && m.body["id"] == 20
        && m.body["entityTypeId"] == 21));
}
#[test]
fn null_counters_are_zero_but_missing_or_invalid_values_are_not_invented() {
    let r = Remote::from_raw(
        1,
        20,
        &json!({"id":1,"removedHitPoints":null,"temporaryHitPoints":null,"deathSaves":null}),
    )
    .unwrap();
    assert_eq!(
        r.groups["hp"],
        json!({"removedHitPoints":0,"temporaryHitPoints":0})
    );
    assert_eq!(r.groups["death"], json!({"successCount":0,"failCount":0}));
    let missing = Remote::from_raw(1, 20, &json!({"id":1})).unwrap();
    assert!(!missing.groups.contains_key("hp"));
    assert!(
        Remote::from_raw(
            1,
            20,
            &json!({"id":1,"removedHitPoints":-1,"temporaryHitPoints":0})
        )
        .is_err()
    );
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
    let old = remote();
    let mut sync = CombatSync::default();
    sync.remote = Some(old.clone());
    sync.fresh = true;
    let mut sent = old.groups.clone();
    sent.insert(
        "hp".into(),
        json!({"removedHitPoints":5,"temporaryHitPoints":0}),
    );
    sync.desired = sent.clone();
    sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
    let mut confirmed = old;
    confirmed.groups = sent.clone();
    sync.accept(
        Outcome {
            remote: confirmed,
            blocked: BTreeMap::new(),
        },
        &sent,
    );
    assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
    assert!(sync.blocked.is_empty());
    assert!(sync.dirty());
}
#[test]
fn a_read_with_nothing_to_send_does_not_hold_a_close_and_a_write_does() {
    let old = remote();
    for (lost_reply, restart) in [(false, true), (true, true), (true, false)] {
        let mut sync = CombatSync::default();
        sync.enabled = true;
        sync.desired = old.groups.clone();
        sync.remote = Some(old.clone());
        sync.fresh = true;
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(sync.busy() && !sync.unconfirmed());
        let mut sent = old.groups.clone();
        sent.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
        sent.get_mut("slots").unwrap()["level1"] = 2.into();
        sync.desired = sent.clone();
        sync.check_now();
        sync.dispatch(|_, _| mpsc::channel().1);
        let review = StopSync::review(std::iter::once(("Mira".into(), &sync))).unwrap();
        assert!(review.sent.is_empty(), "Read now cannot send edits");
        assert_eq!(review.changes, ["Mira"]);
        sync.blocked = ["hp", "slots"]
            .map(|key| (key.to_owned(), "Conflict".into()))
            .into();
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(!sync.writing(), "blocked groups cannot go");
        sync.blocked.clear();
        sync.dispatch(|_, _| mpsc::channel().1);
        assert!(sync.writing(), "this request can send edits");
        assert_eq!(sync.progress(), Some("Waiting for confirmation"));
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
    let mut sync = CombatSync::default();
    sync.enabled = true;
    sync.remote = Some(remote());
    sync.fresh = true;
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
    let old = remote();
    let mut sync = CombatSync::default();
    sync.remote = Some(old.clone());
    sync.fresh = true;
    sync.desired = old.groups.clone();
    sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
    let sent = sync.desired.clone();
    sync.accept(
        Outcome {
            remote: old.clone(),
            blocked: BTreeMap::new(),
        },
        &sent,
    );
    assert_eq!(sync.desired, sent);
    let mut changed = old;
    changed.groups.get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
    sync.accept(
        Outcome {
            remote: changed,
            blocked: BTreeMap::new(),
        },
        &sent,
    );
    assert_eq!(sync.desired, sent);
    assert!(sync.blocked.contains_key("hp"));
    sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
    sync.desired.get_mut("hp").unwrap()["temporaryHitPoints"] = 5.into();
    let row = &sync.conflict_rows()[0];
    assert_eq!(row.use_label, "Use 18/30 HP, 3 temporary HP in Splat");
    assert_eq!(
        row.keep_label,
        "Send 18/30 HP, 5 temporary HP to D&D Beyond"
    );
    assert_eq!(
        describe_change(
            "slots",
            Some(&json!({"level1": 1, "level2": 3})),
            Some(&json!({"level1": 1, "level2": 0})),
            0
        ),
        "Level 2: 3 spent"
    );
}
fn full_remote(can_edit: bool) -> Remote {
    Remote::from_raw(
        123,
        30,
        &json!({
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
        }),
    )
    .unwrap()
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
    let out = exchange(&mut fake, Some(&old), &desired, &BTreeSet::new(), false).unwrap();
    assert!(out.blocked.is_empty(), "{:?}", out.blocked);
    assert_eq!(out.remote.groups, desired);
    let sent: Vec<_> = fake
        .writes
        .iter()
        .map(|w| (w.route.as_str(), w.body.clone()))
        .collect();
    assert_eq!(
        sent,
        vec![
            (
                "/creature/hp",
                json!({"characterId": 123, "id": 9, "removedHitPoints": 11, "temporaryHitPoints": 4})
            ),
            (
                "/inventory/currency/gold",
                json!({"characterId": 123, "amount": 35, "destinationEntityId": 123, "destinationEntityTypeId": CHARACTER_ENTITY_TYPE})
            ),
            (
                "/inventory/currency/platinum",
                json!({"characterId": 123, "amount": 1, "destinationEntityId": 123, "destinationEntityTypeId": CHARACTER_ENTITY_TYPE})
            ),
            (
                "/life/hp/bonus",
                json!({"characterId": 123, "bonusHitPoints": -5})
            ),
            (
                "/character/inspiration",
                json!({"characterId": 123, "inspiration": true})
            ),
            (
                "/inventory/item/charge",
                json!({"characterId": 123, "id": 8, "charges": 3})
            ),
            (
                "/inventory/item/quantity",
                json!({"characterId": 123, "id": 8, "quantity": 2})
            ),
        ]
    );
    // Each write is read back before the next.
    assert_eq!(fake.read_count, 1 + sent.len());
}
#[test]
fn new_groups_refuse_values_the_sheet_cannot_hold() {
    let r = full_remote(true);
    let wand =
        |quantity: i64, charges: i64| json!({"id": 8, "quantity": quantity, "charges": charges});
    assert!(mutations(&r, "item/8", &wand(0, 2)).is_err());
    assert!(
        mutations(
            &r,
            "item/8",
            &json!({"id": 99, "quantity": 1, "charges": 2})
        )
        .is_err()
    );
    // The sheet works maximums out itself, so the stat block's numbers are not limits.
    assert!(mutations(&r, "item/8", &wand(1, 8)).is_ok());
    // JSON field order does not affect the mutation.
    assert!(mutations(&r, "item/8", &json!({"charges": 8, "id": 8, "quantity": 1})).is_ok());
    let summon = json!({"id": 9, "removedHitPoints": 12, "temporaryHitPoints": 0});
    assert!(mutations(&r, "creature/9", &summon).is_ok());
    assert!(mutations(&r, "hp_bonus", &json!({"bonusHitPoints": 1000})).is_err());
    assert!(mutations(&r, "inspiration", &json!({"inspiration": 1})).is_err());
    assert!(
        mutations(
            &r,
            "currency",
            &json!({"pp": 0, "gp": -1, "ep": 0, "sp": 2, "cp": 1})
        )
        .is_err()
    );
    assert!(mutations(&r, "item/8", &wand(2, 7)).is_ok());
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
    let mut fake = Fake::new(r.clone());
    let (_, taken) = act(&mut fake, &short).unwrap();
    assert_eq!(taken, Ok(()));
    assert_eq!((fake.read_count, fake.writes.len()), (2, 1));
    let w = &fake.writes[0];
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
    let mut fake = ReadsOnly::new(r.clone());
    let (_, taken) = act(&mut fake, &too_many).unwrap();
    assert!(taken.is_err());

    // Restore to life goes only while the new read still shows 0 HP.
    let mut alive = r.clone();
    alive.groups.insert(
        "hp".into(),
        json!({"removedHitPoints": 10, "temporaryHitPoints": 0}),
    );
    let mut fake = ReadsOnly::new(alive);
    let (_, taken) = act(&mut fake, &SheetAction::RestoreLife { full: false }).unwrap();
    assert!(matches!(taken, Err(e) if e.contains("no longer at 0 HP")));
    let mut fake = Fake::new(r.clone());
    let _ = act(&mut fake, &SheetAction::RestoreLife { full: false }).unwrap();
    assert_eq!(
        (
            fake.writes[0].method.clone(),
            fake.writes[0].route.as_str(),
            fake.writes[0].body.clone()
        ),
        (
            Method::PUT,
            "/life/restore",
            json!({"characterId": 123, "totalHp": 30, "restoreType": 2})
        )
    );

    // A party rest sent outside a sync gets one write and a fresh read.
    let long = SheetAction::LongRest {
        reset_max_hp_bonus: true,
        reduce_exhaustion: true,
    };
    let mut fake = Fake::new(r.clone());
    let sent = sent_once(act(&mut fake, &long));
    assert_eq!(sent.taken, Ok(()));
    assert_eq!((fake.read_count, fake.writes.len()), (2, 1));
    assert_eq!(fake.writes[0].route, "/character/rest/long");
    assert_eq!(
        fake.writes[0].body,
        json!({"characterId": 123, "resetMaxHpModifier": true, "adjustConditionLevel": true})
    );
    let mut fake = Fake::new(full_remote(false));
    let sent = sent_once(act(&mut fake, &long));
    assert!(matches!(sent.taken, Err(e) if e.contains("cannot edit")));
    assert!(
        fake.writes.is_empty(),
        "a sheet this sign-in cannot edit gets nothing"
    );
    let mut fake = Fake::new(r);
    fake.failure_after_apply = true;
    let sent = sent_once(act(&mut fake, &long));
    assert!(matches!(sent.taken, Err(e) if e.contains("Check the sheet")));
    assert_eq!(
        (fake.read_count, fake.writes.len()),
        (2, 1),
        "an uncertain write is read back without sending it again"
    );
}
#[test]
fn a_rest_waits_for_unsent_changes_and_conflicts_and_goes_only_once() {
    let r = full_remote(true);
    let mut sync = CombatSync::default();
    sync.enabled = true;
    sync.desired = r.groups.clone();
    sync.remote = Some(r.clone());
    sync.fresh = true;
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
    let review = StopSync::review(std::iter::once(("Mira".into(), &sync))).unwrap();
    assert_eq!(review.queued, ["Mira · long rest"]);
    assert!(review.sent.is_empty());
    // #1099: stopping sync drops a rest that has not gone, and the panel says so.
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
    let review = StopSync::review(std::iter::once(("Mira".into(), &sync))).unwrap();
    assert_eq!(review.sent, ["Mira · long rest"]);
    assert!(review.queued.is_empty());
    sync.stop();
    assert!(matches!(&sync.notice, Some(Err(words)) if words.contains("Check the sheet")));
    sync.start();
    assert!(!sync.awaiting_action(), "restarting never repeats the rest");
}
