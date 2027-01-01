//! D&D Beyond in a fight: what each player's sheet and the fight tell each other.
use super::*;
use crate::combat_sync::{CONDITIONS, CombatSync, SyncState};
use splat_content::combat::exhaustion_alone;

type Groups = BTreeMap<String, serde_json::Value>;

const HP: &str = "hp";
const DEATH: &str = "death";
const STATES: &str = "conditions";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartySync {
    Start(Vec<usize>),
    Stop(Vec<usize>),
}

pub(super) fn remote_identity(p: &Participant) -> Option<(String, String)> {
    let external = p.definition.fields.get("splat_external")?;
    if external.get("provider").and_then(Value::as_str) != Some("dndbeyond") {
        return None;
    }
    let id = |key| Some(external.get(key)?.as_str()?.to_owned());
    Some((id("campaign_id")?, id("character_id")?))
}

pub(super) fn recognized_condition(text: &str) -> Option<(u64, serde_json::Value)> {
    if let Some(level) = exhaustion_alone(text) {
        return Some((4, level.into()));
    }
    let mut known = CONDITIONS.into_iter();
    let (id, _) = known.find(|(_, name)| text.eq_ignore_ascii_case(name))?;
    Some((id, (id == 4).then_some(1).into()))
}

pub(super) fn apply_sheet_values(p: &mut Participant, values: &Groups, max_hp: Option<i64>) {
    if let (Some(max), Some(hp)) = (max_hp, values.get(HP)) {
        p.max_hp = Some(max);
        let removed = hp["removedHitPoints"].as_i64().unwrap_or(0);
        p.set_hp(Some((max - removed).max(0)));
        p.temporary_hp = hp["temporaryHitPoints"].as_i64().unwrap_or(0);
    }
    if let Some(death) = values
        .get(DEATH)
        .filter(|_| p.hp().is_none_or(|hp| hp == 0))
    {
        let count = |key: &str| death[key].as_u64().unwrap_or(0).min(3) as u8;
        p.set_death_saves(count("successCount"), count("failCount"));
    }
    let Some(on_sheet) = values.get(STATES).and_then(serde_json::Value::as_object) else {
        return;
    };
    let conditions = std::mem::take(&mut p.conditions);
    let known = |c: &Condition| recognized_condition(c.name()).map(|(id, _)| id);
    let (mut official, own): (Vec<_>, Vec<_>) =
        conditions.into_iter().partition(|c| known(c).is_some());
    p.conditions = own;
    for (id, name) in CONDITIONS {
        let Some(level) = on_sheet.get(&id.to_string()) else {
            continue;
        };
        let words = if id == 4 {
            format!("Exhaustion ({})", level.as_u64().unwrap_or(1))
        } else {
            name.to_owned()
        };
        p.conditions
            .push(match official.iter().position(|c| known(c) == Some(id)) {
                Some(at) => official.remove(at).renamed(words),
                None => Condition::Label(words),
            });
    }
}

fn groups_that_differ(p: &Participant, values: &Groups, max_hp: Option<i64>) -> Vec<&'static str> {
    let mut shown = p.clone();
    apply_sheet_values(&mut shown, values, max_hp);
    differences(&SheetShadow::of(p), &SheetShadow::of(&shown))
}

fn differences(now: &SheetShadow, then: &SheetShadow) -> Vec<&'static str> {
    let official = |shadow: &SheetShadow| {
        let names = shadow.conditions.iter();
        let known = names.filter_map(|c| recognized_condition(c.name()));
        known
            .map(|(id, level)| format!("{id}:{level}"))
            .collect::<BTreeSet<_>>()
    };
    let differs = [
        (HP, (now.hp, now.temp) != (then.hp, then.temp)),
        (
            DEATH,
            (now.successes, now.failures) != (then.successes, then.failures),
        ),
        (STATES, official(now) != official(then)),
    ];
    let differs = differs.into_iter().filter(|(_, differs)| *differs);
    differs.map(|(group, _)| group).collect()
}

fn local_group(
    p: &Participant,
    group: &str,
    values: &Groups,
    max_hp: Option<i64>,
) -> Option<serde_json::Value> {
    let mut sheet = values.get(group)?.clone();
    match group {
        HP => {
            return Some(serde_json::json!({
                "removedHitPoints": (max_hp? - p.hp()?).max(0),
                "temporaryHitPoints": p.temporary_hp,
            }));
        }
        DEATH => return Some(death_saves(p.successes, p.failures)),
        _ => {}
    }
    let on_sheet = sheet.as_object_mut()?;
    for (id, _) in CONDITIONS {
        on_sheet.remove(&id.to_string());
    }
    for condition in &p.conditions {
        if let Some((id, level)) = recognized_condition(condition.name()) {
            on_sheet.insert(id.to_string(), level);
        }
    }
    Some(sheet)
}

fn death_saves(successes: u8, failures: u8) -> serde_json::Value {
    serde_json::json!({"successCount": successes, "failCount": failures})
}

/// The groups that the fight changed since the sheet was read last, or since the start of a fight
/// that has not read it.
fn changed_since(p: &Participant, last_read: Option<&Groups>) -> Vec<&'static str> {
    match last_read {
        Some(values) => groups_that_differ(p, values, p.max_hp),
        None => differences(&SheetShadow::of(p), &p.started),
    }
}

fn hold_local_changes(p: &Participant, sync: &mut CombatSync, matched: Groups) {
    let matched = Some(matched).filter(|matched| !matched.is_empty());
    let confirmed = || (!p.combat_values.is_empty()).then(|| p.combat_values.clone());
    let last_read = matched.or_else(confirmed);
    let changed = changed_since(p, last_read.as_ref());
    let (sheet, max) = (sync.values().clone(), sync.max_hp());
    for group in groups_that_differ(p, &sheet, max) {
        // The DM saw the maximum of the fight, so the missing HP counts from it.
        let local = local_group(p, group, &sheet, p.max_hp.or(max));
        let local = local.filter(|_| changed.contains(&group));
        let Some(local) = local.filter(|local| sheet.get(group) != Some(local)) else {
            continue;
        };
        let same = last_read
            .as_ref()
            .is_some_and(|read| read.get(group) == sheet.get(group));
        if sync.read_only() && same {
            sync.note_while_stopped(group, local);
        } else {
            sync.hold_conflict(group, local);
        }
    }
}

fn send_changes(p: &Participant, shadow: &SheetShadow, sync: &mut CombatSync) {
    let now = SheetShadow::of(p);
    if let Some(mut hp) = sync.values().get(HP).cloned() {
        if now.hp != shadow.hp
            && let (Some(current), Some(max)) = (now.hp, sync.max_hp())
        {
            hp["removedHitPoints"] = (max - current).max(0).into();
        }
        if now.temp != shadow.temp {
            hp["temporaryHitPoints"] = now.temp.into();
        }
        sync.set_group(HP, hp);
    }
    let changed = differences(&now, shadow);
    if changed.contains(&DEATH) {
        sync.set_group(DEATH, death_saves(now.successes, now.failures));
    }
    if changed.contains(&STATES)
        && let Some(states) = local_group(p, STATES, sync.values(), sync.max_hp())
    {
        sync.set_group(STATES, states);
    }
}

fn change_words(before: &Participant, now: &Participant) -> String {
    let mut parts = Vec::new();
    let mut moved = |what: &str, old: Option<i64>, new: Option<i64>| {
        if old != new {
            parts.push(format!("{what} {} → {}", display(old), display(new)));
        }
    };
    moved("maximum HP", before.max_hp, now.max_hp);
    moved("HP", before.hp(), now.hp());
    moved("temp HP", Some(before.temporary_hp), Some(now.temporary_hp));
    let saves = |p: &Participant| format!("{} and {}", p.successes, p.failures);
    if saves(before) != saves(now) {
        parts.push(format!("death saves {} → {}", saves(before), saves(now)));
    }
    if before.concentrates() && !now.concentrates() {
        parts.push("concentration ends".to_owned());
    }
    let id = |c: &Condition| recognized_condition(c.name());
    let official = |p: &Participant, other: &Participant| {
        let on_other = |c: &Condition| other.conditions.iter().any(|o| id(o) == id(c));
        let own = p
            .conditions
            .iter()
            .filter(|c| id(c).is_some() && !on_other(c));
        own.cloned().collect::<Vec<_>>()
    };
    for gone in official(before, now) {
        parts.push(format!("{} removed", gone.name()));
    }
    for added in official(now, before) {
        parts.push(format!("{} added", added.name()));
    }
    parts.join(", ")
}

impl Run {
    pub fn tick_sync(
        &mut self,
        ctx: &StateContext,
        login: Option<&crate::auth::Login>,
        linked: Option<&str>,
    ) -> Vec<Arc<splat::character::EntitySnapshot>> {
        let session = login.and_then(crate::auth::Login::session);
        if login.is_some() && session.is_none() {
            return Vec::new();
        }
        self.connected = session.is_some();
        if !self.connected {
            self.syncs.values_mut().for_each(CombatSync::session_ended);
        }
        if self.stopping().is_some() {
            return Vec::new();
        }
        let ended = self.ended();
        if ended {
            self.syncs
                .retain(|_, sync| !sync.enabled || sync.pending_work() || sync.failed_action());
        } else if self.connected && self.keep_party_synced {
            for index in self.linked_participants() {
                let remote = remote_identity(&self.rows()[index]);
                let here = remote.is_some_and(|(campaign, _)| linked == Some(campaign.as_str()));
                if here
                    && self
                        .syncs
                        .get(&index)
                        .is_none_or(|sync| sync.session_lost())
                {
                    self.syncs.entry(index).or_default().start();
                }
            }
        }
        self.settle_spent_inspiration();
        let mut reads = Vec::new();
        let mut before: Vec<(usize, Participant, bool)> = Vec::new();
        let mut identities = BTreeSet::new();
        let mut changed = false;
        for (&index, sync) in &mut self.syncs {
            if ended && sync.enabled && !sync.pending_work() {
                continue;
            }
            if sync.updated {
                self.notice = None;
            }
            let p = &mut self.state.participants[index];
            let Some((campaign, id)) = remote_identity(p) else {
                continue;
            };
            let refused = if linked != Some(campaign.as_str()) {
                Some("Link this campaign to the character’s D&D Beyond campaign to sync.")
            } else if sync.enabled && !identities.insert(id.clone()) {
                Some("Another participant is already syncing this character.")
            } else {
                None
            };
            if let Some(words) = refused {
                sync.stop();
                sync.error = Some(words.into());
                continue;
            }
            if sync.stopped_after_read() {
                let (values, max) = (sync.values().clone(), sync.max_hp());
                for group in groups_that_differ(p, &values, max) {
                    if let Some(local) = local_group(p, group, &values, max) {
                        sync.note_while_stopped(group, local);
                    }
                }
            }
            if let Some(shadow) = self.sync_shadows.get(&index).filter(|_| sync.ready()) {
                send_changes(p, shadow, sync);
            }
            reads.extend(sync.tick(ctx, session.clone(), &campaign, &id).sheet);
            let matched = sync.take_matched();
            let first_read = matched.is_some();
            if let Some(matched) = matched {
                hold_local_changes(p, sync, matched);
            }
            if !sync.ready() {
                self.sync_shadows.remove(&index);
                continue;
            }
            let identity = (campaign, id);
            changed |= if sync.read_only() {
                self.read_only_sheets.insert(identity)
            } else {
                self.read_only_sheets.remove(&identity)
            };
            let old = p.clone();
            apply_sheet_values(p, sync.values(), sync.max_hp());
            let shadow = SheetShadow::of(p);
            let moved =
                old.max_hp != p.max_hp || !differences(&SheetShadow::of(&old), &shadow).is_empty();
            let confirmed = sync.confirmed().cloned().unwrap_or_default();
            changed |= moved || p.combat_values != confirmed;
            p.combat_values = confirmed;
            self.sync_shadows.insert(index, shadow);
            if moved {
                let by_sheet = !sync.chose_remote && (sync.updated || first_read);
                before.push((index, old, by_sheet));
            }
            (sync.updated, sync.chose_remote) = (false, false);
        }
        if changed {
            self.changed();
            if !before.is_empty() {
                self.sheets_changed(before);
            }
            self.count_step();
            self.autosave();
        }
        reads
    }

    fn sheets_changed(&mut self, rows: Vec<(usize, Participant, bool)>) {
        let (sheets, choices): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|(.., by_sheet)| *by_sheet);
        let line = |(row, old, _): &(usize, Participant, bool)| {
            let now = &self.rows()[*row];
            (now.shown_name(), change_words(old, now))
        };
        let lines: Vec<_> = sheets.iter().map(line).collect();
        let removed = self.end_steps(sheets.iter().map(|row| row.0).collect());
        self.note_sheets(&lines, removed);
        if !choices.is_empty() {
            self.choose_sheets(choices);
        }
    }

    /// The sheet's values that the DM chose for these rows are one step.
    pub(super) fn choose_sheets(&mut self, rows: Vec<(usize, Participant, bool)>) {
        let who = match &rows[..] {
            [(row, ..)] => self.rows()[*row].name.clone(),
            _ => crate::design::count(rows.len(), "character", "characters"),
        };
        let mut before = self.state.clone();
        for (row, old, _) in rows {
            let now = &self.state.participants[row];
            let (name, words) = (now.shown_name(), change_words(&old, now));
            let line = format!("{name} takes the sheet’s values: {words}.");
            self.state.log.push(line);
            before.participants[row] = old;
        }
        let label = command::StepWords::on("D&D Beyond values", format!(" for {who}"));
        self.state.last_change = Some(label.whole.clone());
        let step = Step::between(before, self.state.clone());
        self.push_step(label, step);
    }

    /// Follow dependencies in the order of each key. Undo loses earlier steps on
    /// the same rows or turns. Redo loses later steps that needed a removed step.
    pub(super) fn end_steps(&mut self, rows: BTreeSet<usize>) -> usize {
        let mut undone = self.steps.split_off(self.step_count());
        self.steps.reverse();
        let mut ended = Vec::new();
        for steps in [&mut self.steps, &mut undone] {
            let (mut rows, mut turns, mut phase) = (rows.clone(), false, false);
            let mut missing_lines = 0;
            steps.retain_mut(|step| {
                if !step.live() {
                    return false;
                }
                let own = step.rows.keys().any(|row| rows.contains(row));
                if phase || own || turns && step.turns() {
                    rows.extend(step.rows.keys());
                    turns |= step.turns();
                    phase |= step.rest[0].phase != step.rest[1].phase;
                    if step.applied() {
                        self.committed.keep(step);
                        ended.insert(0, step.words.clone());
                    } else {
                        missing_lines += step.log.1.len();
                    }
                    return false;
                }
                step.log.0 -= missing_lines;
                true
            });
        }
        self.steps.reverse();
        self.steps.extend(undone);
        if !ended.is_empty() {
            let line = format!("Sheet update removed Undo steps: {}.", ended.join("; "));
            self.state.log.push(line);
        }
        ended.len()
    }

    pub(super) fn note_sheets(&mut self, sheets: &[(String, String)], removed: usize) {
        let line = |(name, words): &(String, String)| format!("{name}’s sheet changed: {words}");
        if sheets.is_empty() {
            return;
        }
        let mut lines: Vec<_> = sheets.iter().map(|sheet| line(sheet) + ".").collect();
        self.state.log.extend(lines.iter().cloned());
        if removed > 0 {
            let steps = crate::design::count(removed, "earlier step", "earlier steps");
            lines.push(format!("Undo no longer takes back {steps}."));
        }
        self.notice = Some(lines.join(" "));
    }

    pub fn first_sync_in(&self, state: SyncState) -> Option<usize> {
        let mut syncs = self.syncs.iter();
        syncs
            .find(|(_, sync)| sync.state() == state)
            .map(|(index, _)| *index)
    }

    pub fn review_conflict(&mut self, key: Option<&str>) -> Option<usize> {
        self.review_sync(key, SyncState::Conflict)
    }

    pub fn review_error(&mut self, key: Option<&str>) -> Option<usize> {
        self.review_sync(key, SyncState::Error)
    }

    fn review_sync(&mut self, key: Option<&str>, state: SyncState) -> Option<usize> {
        let index = match key {
            Some(key) => self.row_of(key)?,
            None => self.first_sync_in(state)?,
        };
        if self.sync_word(index) != Some(state) {
            return None;
        }
        self.put_action_aside();
        self.select(index);
        self.page.focus = None;
        self.page.show(if state == SyncState::Error {
            Panel::Record
        } else {
            Panel::Reference
        });
        self.page.scroll = true;
        self.page.wants_side_closed = true;
        Some(index)
    }

    pub fn synced(
        &self,
        wanted: impl Fn(&CombatSync) -> bool,
    ) -> impl Iterator<Item = &Participant> {
        let syncs = self.syncs.iter().filter(move |(_, sync)| wanted(sync));
        syncs.filter_map(|(index, _)| self.rows().get(*index))
    }

    pub fn sync_names(&self, wanted: impl Fn(&CombatSync) -> bool) -> Vec<String> {
        self.synced(wanted).map(|p| p.name.clone()).collect()
    }

    pub fn pending_sync(&self) -> bool {
        self.syncs.values().any(CombatSync::pending_work)
    }

    pub fn stranded_names(&self) -> Vec<String> {
        self.sync_names(CombatSync::stranded)
    }

    pub fn sync_loss(&self) -> Option<String> {
        let changes = self.syncs.iter().filter_map(|(index, sync)| {
            let groups = sync.unsent_group_names();
            let name = self.rows().get(*index)?.shown_name();
            (!groups.is_empty()).then(|| format!("{name} ({})", groups.join(", ")))
        });
        let changes = changes.collect::<Vec<_>>().join(", ");
        (!changes.is_empty()).then(|| format!("Closing loses unconfirmed changes for {changes}."))
    }

    pub fn close_block(&self) -> Option<&'static str> {
        let blocks = self.syncs.values().any(CombatSync::blocks_close);
        blocks.then_some(CLOSE_BLOCKED)
    }

    pub fn keep_party_synced(&mut self) {
        self.keep_party_synced = true;
        self.changed();
    }

    pub fn linked_participants(&self) -> Vec<usize> {
        let rows = self.state.here();
        rows.filter(|(_, p)| remote_identity(p).is_some())
            .map(|(index, _)| index)
            .collect()
    }

    /// The sheet of this row has not got a change. After a read the live sync says so. Before one,
    /// also after a restart, the run file does.
    pub(super) fn sheet_waits(&self, row: usize) -> bool {
        let sync = self.syncs.get(&row);
        sync.is_some_and(CombatSync::pending_work) || self.waits_in_file(row)
    }

    /// A change of this player is only in the run file, because the sheet was not read yet. A sheet
    /// that this sign-in cannot edit waits for nothing.
    fn waits_in_file(&self, row: usize) -> bool {
        let sync = self.syncs.get(&row);
        let settled = sync.is_some_and(|sync| sync.ready() || sync.read_only());
        self.keep_party_synced && !settled && self.state.has(row) && self.unsent(&self.rows()[row])
    }

    /// The players whose sheet does not get a change before the next sync.
    pub fn unsent_names(&self) -> Vec<String> {
        let stranded = |row| self.syncs.get(&row).is_some_and(CombatSync::stranded);
        let waits = |row| stranded(row) || self.waits_in_file(row);
        let rows = self.state.here().filter(|(row, _)| waits(*row));
        rows.map(|(_, p)| p.shown_name()).collect()
    }

    /// Before reconnection, only the last read can say if the sheet takes writes.
    fn unsent(&self, p: &Participant) -> bool {
        let Some(sheet) = remote_identity(p) else {
            return false;
        };
        let last_read = (!p.combat_values.is_empty()).then_some(&p.combat_values);
        !self.read_only_sheets.contains(&sheet) && !changed_since(p, last_read).is_empty()
    }

    pub(super) fn unsent_players(&self) -> impl Iterator<Item = (usize, &Participant)> {
        self.state.here().filter(|(_, p)| self.unsent(p))
    }

    pub fn party_sync_plan(&self) -> PartySync {
        let linked = self.linked_participants();
        let sync = |i: &usize| self.syncs.get(i);
        let on = |i: &usize| sync(i).is_some_and(|s| s.enabled);
        if self.keep_party_synced || self.ended() {
            let held = |i: &usize| on(i) || sync(i).is_some_and(CombatSync::session_lost);
            return PartySync::Stop(linked.into_iter().filter(held).collect());
        }
        let (on, off): (Vec<usize>, Vec<usize>) = linked.into_iter().partition(on);
        if on.is_empty() {
            return PartySync::Start(off);
        }
        let can_start = |i: &usize| sync(i).is_none_or(|s| s.error.is_none() || s.session_lost());
        let off: Vec<usize> = off.into_iter().filter(can_start).collect();
        if off.is_empty() {
            PartySync::Stop(on)
        } else {
            PartySync::Start(off)
        }
    }

    pub(super) fn apply_party_sync(&mut self, plan: PartySync) {
        match plan {
            PartySync::Stop(rows) => {
                for index in rows {
                    self.syncs.entry(index).or_default().stop();
                }
            }
            PartySync::Start(rows) => {
                for index in rows {
                    let sync = self.syncs.entry(index).or_default();
                    sync.start();
                    if self.simulate_connection {
                        sync.keep_without_connection();
                    }
                }
            }
        }
    }

    pub(super) fn settle_spent_inspiration(&mut self) {
        let mut confirmed = Vec::new();
        for (&row, sync) in &mut self.syncs {
            let Some(p) = self.state.participants.get(row) else {
                continue;
            };
            if !self.spent_inspiration.contains(&p.key) {
                continue;
            }
            let has = |groups: &Groups| Some(groups.get("inspiration")?["inspiration"] == true);
            if sync.ready() && !sync.read_only() && has(sync.values()) == Some(true) {
                sync.set_group("inspiration", serde_json::json!({"inspiration": false}));
            }
            if sync.confirmed().and_then(has) == Some(false) && has(sync.values()) != Some(true) {
                confirmed.push(p.key.clone());
            }
        }
        for key in confirmed {
            self.spent_inspiration.remove(&key);
            self.changed();
        }
    }
}
