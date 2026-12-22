//! D&D Beyond in a fight: what each player's sheet and the fight tell each other.
use super::*;
use crate::combat_sync::{CONDITIONS, CombatSync, SyncState};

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
    let level = |text: &str| {
        let level = text.strip_prefix("Exhaustion (")?.strip_suffix(')')?;
        level.parse::<u64>().ok().filter(|n| (1..=6).contains(n))
    };
    CONDITIONS.into_iter().find_map(|(id, name)| {
        if text.eq_ignore_ascii_case(name) {
            let level = (id == 4).then_some(1);
            return Some((id, level.into()));
        }
        level(text)
            .filter(|_| id == 4)
            .map(|level| (id, level.into()))
    })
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
        (p.successes, p.failures) = (count("successCount"), count("failCount"));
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

fn hold_local_changes(p: &Participant, sync: &mut CombatSync, matched: Groups) {
    let matched = Some(matched).filter(|matched| !matched.is_empty());
    let confirmed = || (!p.combat_values.is_empty()).then(|| p.combat_values.clone());
    let last_read = matched.or_else(confirmed);
    let changed = match &last_read {
        Some(values) => groups_that_differ(p, values, p.max_hp),
        None => differences(&SheetShadow::of(p), &p.started),
    };
    let (sheet, max) = (sync.values().clone(), sync.max_hp());
    for group in groups_that_differ(p, &sheet, max) {
        let local = local_group(p, group, &sheet, max).filter(|_| changed.contains(&group));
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
        let mut before = self.state.clone();
        let (mut sheets, mut choices) = (Vec::new(), Vec::new());
        let mut lines = Vec::new();
        for (index, old, by_sheet) in rows {
            let now = &self.rows()[index];
            let line = (now.shown_name(), change_words(&old, now));
            if by_sheet {
                sheets.push(index);
                lines.push(line);
            } else {
                choices.push(index);
                let (name, words) = line;
                self.log_everywhere(format!("{name} takes the sheet’s values: {words}."));
            }
            before.participants[index] = old;
        }
        before.log.clone_from(&self.state.log);
        let removed = self.reconcile_sync_history(&before, &sheets, &choices);
        self.note_sheets(&lines, removed);
    }

    /// A step that touched one of these rows ends as a whole. So does an older step on
    /// anything else that it touched: its Undo would take back half of the ended step.
    pub(super) fn reconcile_sync_history(
        &mut self,
        before: &State,
        rows: &[usize],
        choices: &[usize],
    ) -> usize {
        self.undone.clear();
        let now = &self.state.participants;
        let turn = |s: &State| {
            let (order, phase, loot) = (s.order.clone(), s.phase.clone(), s.loot.clone());
            (order, s.cursor, s.round, phase, loot)
        };
        // What each older Undo leaves as it is: rows, the turn, and lines of the Log.
        let mut stays: BTreeMap<_, _> = rows.iter().map(|&row| (row, now[row].clone())).collect();
        let (mut turned, mut lines) = (None::<State>, Vec::new());
        let keep = |state: &mut State, stays: &BTreeMap<usize, Participant>| {
            for (&row, p) in stays {
                match state.participants.get_mut(row) {
                    Some(old) => *old = p.clone(),
                    None => state.participants.push(p.clone()),
                }
            }
        };
        let choice = (!choices.is_empty()).then(|| {
            let mut state = before.clone();
            keep(&mut state, &stays);
            let who = match choices {
                &[index] => now[index].name.clone(),
                _ => crate::design::count(choices.len(), "character", "characters"),
            };
            Step {
                state,
                label: format!("D&D Beyond values for {who}"),
                ..Step::default()
            }
        });
        let (mut kept, mut dropped) = (Vec::new(), Vec::new());
        let mut later = before.clone();
        for mut step in std::mem::take(&mut self.steps).into_iter().rev() {
            let old = step.state.clone();
            let differs = |row: &usize| {
                let was = old.participants.get(*row);
                was.is_none_or(|was| was.edited(&later.participants[*row]))
            };
            let touched: Vec<_> = (0..later.participants.len()).filter(differs).collect();
            let turns = turn(&old) != turn(&later);
            if touched.iter().any(|row| stays.contains_key(row)) || (turns && turned.is_some()) {
                for row in touched {
                    let p = || later.participants[row].clone();
                    stays.entry(row).or_insert_with(p);
                }
                let same = old.log.iter().zip(&later.log).take_while(|(a, b)| a == b);
                let at = same.count();
                let new = later.log.len().saturating_sub(old.log.len());
                lines.splice(0..0, later.log[at..].iter().take(new).cloned());
                if turns && turned.is_none() {
                    turned = Some(later);
                }
                dropped.push(step.label);
            } else {
                keep(&mut step.state, &stays);
                step.state.log.extend(lines.iter().cloned());
                if let Some(turned) = &turned {
                    let state = &mut step.state;
                    let now = turn(turned);
                    (
                        state.order,
                        state.cursor,
                        state.round,
                        state.phase,
                        state.loot,
                    ) = now;
                    state.sides = turned.sides.clone();
                }
                kept.push(step);
            }
            later = old;
        }
        kept.reverse();
        dropped.reverse();
        self.steps = kept;
        if !dropped.is_empty() {
            self.log_everywhere(format!(
                "Sheet update removed Undo steps: {}.",
                dropped.join("; ")
            ));
        }
        if let Some(step) = choice {
            self.state.last_change = Some(step.label.clone());
            self.push_step(step);
            self.dock.offer = None;
        }
        dropped.len()
    }

    pub(super) fn log_everywhere(&mut self, line: String) {
        for step in &mut self.steps {
            step.state.log.push(line.clone());
        }
        self.state.log.push(line);
    }

    pub(super) fn note_sheets(&mut self, sheets: &[(String, String)], removed: usize) {
        let line = |(name, words): &(String, String)| format!("{name}’s sheet changed: {words}");
        if sheets.is_empty() {
            return;
        }
        let mut lines: Vec<_> = sheets.iter().map(|sheet| line(sheet) + ".").collect();
        lines
            .iter()
            .cloned()
            .for_each(|line| self.log_everywhere(line));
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

    pub fn review_error(&mut self) -> Option<usize> {
        self.review_sync(None, SyncState::Error)
    }

    fn review_sync(&mut self, key: Option<&str>, state: SyncState) -> Option<usize> {
        let index = match key {
            Some(key) => self.row_of(key)?,
            None => self.first_sync_in(state)?,
        };
        if self.sync_word(index) != Some(state) {
            return None;
        }
        self.select(index);
        self.end_action();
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
        let rows = self.rows().iter().enumerate();
        rows.filter(|(_, p)| remote_identity(p).is_some())
            .map(|(index, _)| index)
            .collect()
    }

    pub(super) fn unsent_players(&self) -> impl Iterator<Item = (usize, &Participant)> {
        self.rows().iter().enumerate().filter(|(_, p)| {
            remote_identity(p).is_some()
                && !if p.combat_values.is_empty() {
                    differences(&SheetShadow::of(p), &p.started)
                } else {
                    groups_that_differ(p, &p.combat_values, p.max_hp)
                }
                .is_empty()
        })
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
