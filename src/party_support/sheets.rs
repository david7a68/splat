//! Character viewer, with combat sync on from the time Splat connects to D&D Beyond.
use crate::library::reader::SpellDisplay;
use crate::party_bar::HpFrom;
use crate::rolls::{Chip, SpellOccurrence};
use crate::state_context::StateContext;
use crate::{
    auth::Login,
    design::{self, Status, colors, icons},
    party_sync::{Reader, Stored},
};
use serde_json::Value;
use splat::character::EntitySnapshot;
use splat::content::dice_text::{D20, DamagePart, RollLink};
use splat_campaign::encounter_run::{Carry, FightRow, effect::Condition};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;
#[path = "linked.rs"]
mod linked;
pub use linked::{DiscardedSheet, PendingSheet, SheetOwner, SheetStep};

/// Each new fight replaces the values and their source together, for its participants only.
#[derive(Clone, PartialEq, Eq)]
struct FightHp {
    run: Uuid,
    name: String,
    values: (i64, i64),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Tonight {
    rest_order: u64,
    pub full: bool,
    pub missing: Vec<String>,
    fights: BTreeMap<Uuid, FightHp>,
}

impl Tonight {
    pub fn new(rest_order: u64, full: bool) -> Self {
        Self {
            rest_order,
            full,
            missing: Vec::new(),
            fights: BTreeMap::new(),
        }
    }

    pub fn after_fight(&mut self, run: Uuid, name: &str, values: BTreeMap<Uuid, (i64, i64)>) {
        for (id, values) in values {
            self.fights.insert(
                id,
                FightHp {
                    run,
                    name: name.to_owned(),
                    values,
                },
            );
        }
    }

    pub fn has_fights(&self) -> bool {
        !self.fights.is_empty()
    }

    /// The next encounter needs the surviving values and one summary of their sources.
    fn carry(&self) -> Carry {
        let mut fights = self.fights.values();
        let from = match fights.next() {
            None => "the long rest".to_owned(),
            Some(first) if fights.any(|other| other.run != first.run) => {
                "several fights".to_owned()
            }
            Some(first) => first.name.clone(),
        };
        Carry {
            rest_order: self.rest_order,
            from,
            full: self.full,
            values: self
                .fights
                .iter()
                .map(|(id, fight)| (*id, fight.values))
                .collect(),
            missing: self.missing.clone(),
        }
    }
}

#[derive(Default)]
pub struct Party {
    draft_editor: splat_content::recovery::Editor,
    /// HP from the current session's fights and restoring long rest.
    tonight: crate::design::memo::Revised<Option<Tonight>>,
    pub reader: Reader,
    linked: std::collections::BTreeMap<SheetOwner, linked::Linked>,
    connected: bool,
    /// The local campaign that owns the linked sheets and the pending decision.
    campaign: Option<uuid::Uuid>,
    /// One choice per local campaign, even while no sheet has edits.
    pub sync_off: std::collections::BTreeSet<uuid::Uuid>,
    /// An explicit choice, unlike the first member the roster shows by default.
    pub opened: std::collections::BTreeMap<uuid::Uuid, String>,
    pub stopping: Option<crate::combat_sync::StopSync>,
    pub discarded: design::Results<SheetOwner, DiscardedSheet>,
    /// Sync was on when the connection ended, so it stopped. The rail says so.
    pub sync_stopped: bool,
    /// Open the combat sync control when the rail links here.
    pub wants_combat_sync: bool,
    /// The members the DM made on the Party page (`members::ByHand`).
    pub by_hand: crate::members::ByHand,
    /// Members whose sheet took a long rest, with the fight whose value
    /// the rest replaced (`long_rest_taken`).
    rested: std::collections::BTreeMap<uuid::Uuid, uuid::Uuid>,
}

/// The HP a member carries into every summary, with the source that supplied it.
#[derive(Clone, Copy)]
pub struct CurrentHp<'a> {
    pub hp: Option<i64>,
    pub max: Option<i64>,
    pub temp: i64,
    pub from: HpFrom,
    pub source: Option<&'a str>,
}

impl Party {
    pub fn sheet_read_failed(&self, id: &str) -> bool {
        self.reader.errors.contains_key(id)
            || self.combat_for(id).is_some_and(|sync| sync.read_failed())
    }

    /// The newest full read, from the sync editor or from the campaign.
    pub fn most_recent_sheet(&self, id: &str) -> Option<&EntitySnapshot> {
        match (
            self.combat_for(id).and_then(|sync| sync.record()),
            self.reader.sheet(id),
        ) {
            (Some(live), Some(saved)) if saved.source.fetched_at > live.source.fetched_at => {
                Some(saved)
            }
            (live, saved) => live.or(saved),
        }
    }

    /// A read of the party is running. The rail shows a spinner beside Connected.
    pub fn busy(&self) -> bool {
        self.reader.loading()
    }

    /// Keeps every sheet current, whichever page is showing. The shell calls this every frame.
    /// Returns true if a confirmed long rest means the starting HP needs a fresh look.
    pub fn sync(
        &mut self,
        ctx: &StateContext,
        campaign: Option<&splat_campaign::campaign::Campaign>,
        login: Option<&Login>,
        visible: bool,
    ) -> bool {
        let session = login.and_then(Login::session);
        self.connected = session.is_some();
        let local = campaign.map(|c| c.id);
        if local != self.campaign {
            // The window checkpoints the old campaign before leaving it.
            self.campaign = local;
            self.linked.clear();
            self.discarded = design::Results::default();
            self.stopping = None;
            self.sync_stopped = false;
            self.wants_combat_sync = false;
            if let Some(id) = local.and_then(|local| self.opened.get(&local))
                && let Ok(id) = id.parse::<uuid::Uuid>()
                && self.by_hand.form.is_none()
                && self.by_hand.member(id).is_some()
            {
                self.by_hand.select(id);
            }
        }
        let campaign =
            campaign.and_then(|c| Some((c.id, c.dndbeyond_campaign_id.clone()?, c.path.clone())));
        let wake = self.connected && campaign.is_some();
        // Scope changes discard old replies before the reader polls.
        let before = self.reader.revision.revision();
        let preferred = local
            .and_then(|local| self.opened.get(&local))
            .map(String::as_str);
        self.reader.sync(ctx, login, campaign, preferred, visible);
        if before != self.reader.revision.revision() {
            self.refresh_sheet_names();
        }
        // A renewal can still answer. Keep pending sheet work until it does.
        if login.is_some() && session.is_none() {
            return false;
        }
        let rested = self.tick_combat(ctx, session, visible);
        if wake {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        rested
    }

    /// A sheet read outside the reader (a sync's read, the read after a rest the DM sent):
    /// the party's copy, the cache and the campaign's copy take it. It gets here on the frame's
    /// thread. With the same sheet, only its age changes, and that is not worth a write to disk.
    pub fn take_read(&mut self, record: EntitySnapshot) {
        let id = record.source.character_id.clone();
        // A worker may have saved a different sheet without publishing
        // its answer yet. In that case restore the disk copy as well.
        let raced = self.reader.supersede(&id);
        let same = self
            .reader
            .sheets
            .get(&id)
            .is_some_and(|old| old.source.content_hash == record.source.content_hash);
        if raced || !same {
            if let Some(scope) = self.reader.local_scope() {
                let saved = crate::hermetic::character_cache()
                    .and_then(|cache| cache.save(scope, &record))
                    .map(|_| ());
                self.reader.stored(Stored::Sheet(id.clone()), saved);
            }
            self.reader.save_campaign_copy(&id, &record);
        }
        self.reader.accept_live(record);
        self.refresh_sheet_names();
    }

    /// D&D Beyond took a long rest for one member, from Party or the DM screen. Tonight's fights
    /// no longer give that member's HP: the sheet does, until a later fight gives them a value.
    /// The mark names the fight whose value the rest replaced; the app takes that value out of
    /// tonight's values where it builds them (`set_tonight`), so the Party page, the DM screen
    /// and the next fight's start read one answer. It lives for the session of the app.
    pub fn long_rest_taken(&mut self, id: &str) {
        let Some(record) = self.reader.sheets.get(id) else {
            return;
        };
        let splat_id = record.definition.splat_id;
        if let Some(fight) = self.tonight.as_ref().and_then(|t| t.fights.get(&splat_id)) {
            self.rested.insert(splat_id, fight.run);
        }
    }

    /// The fight whose value a long rest on `member`'s sheet replaced, for a test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rested_after(&self, member: uuid::Uuid) -> Option<uuid::Uuid> {
        self.rested.get(&member).copied()
    }

    /// Publish one set of values to the party and the next encounter. A rest on a
    /// character's sheet replaces only that character's value from that particular run.
    pub fn set_tonight(&mut self, mut tonight: Option<Tonight>) -> Option<Carry> {
        if let Some(session) = &mut tonight {
            session
                .fights
                .retain(|id, fight| self.rested.get(id) != Some(&fight.run));
        }
        self.tonight.set(tonight);
        self.tonight().map(Tonight::carry)
    }

    pub fn tonight(&self) -> Option<&Tonight> {
        self.tonight.as_ref()
    }

    /// A sheet may have missed the latest fight, or taken a rest since it.
    pub fn hp_source(&self, id: Uuid, max_hp: Option<i64>) -> Option<&str> {
        self.session_hp(id, max_hp)?.source
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    /// The Party page's copy of a character, for the run's side panel.
    pub fn sheet(&self, id: &str) -> Option<&EntitySnapshot> {
        self.reader.sheet(id)
    }

    fn session_hp(&self, id: Uuid, max: Option<i64>) -> Option<CurrentHp<'_>> {
        let carry = self.tonight()?;
        let (hp, temp, from, source) = if let Some(fight) = carry.fights.get(&id) {
            (
                fight.values.0,
                fight.values.1,
                HpFrom::Tonight,
                fight.name.as_str(),
            )
        } else if carry.full {
            (max?, 0, HpFrom::LongRest, "the long rest")
        } else {
            return None;
        };
        Some(CurrentHp {
            hp: Some(hp),
            max,
            temp,
            from,
            source: Some(source),
        })
    }

    /// The open fight takes precedence over this session, then the sheet.
    pub fn current_hp(
        &self,
        run: &BTreeMap<Uuid, FightRow>,
        id: Uuid,
        max: Option<i64>,
        hp: Option<i64>,
        temp: i64,
    ) -> CurrentHp<'_> {
        if let Some(row) = run.get(&id) {
            return CurrentHp {
                hp: row.hp,
                max: row.max_hp.or(max),
                temp: row.temporary_hp,
                from: HpFrom::Fight,
                source: Some("the open fight"),
            };
        }
        self.session_hp(id, max).unwrap_or(CurrentHp {
            hp,
            max,
            temp,
            from: HpFrom::Sheet,
            source: None,
        })
    }

    pub fn sheet_hp(
        &self,
        run: &BTreeMap<Uuid, FightRow>,
        record: &EntitySnapshot,
    ) -> CurrentHp<'_> {
        self.current_hp(
            run,
            record.definition.splat_id,
            record.stat("max_hp"),
            Some(record.initial.hp),
            record.initial.temporary_hp,
        )
    }

    /// The members' identities in a run, in the party bar's order: the linked members, then
    /// those made by hand.
    pub fn order(&self) -> Vec<uuid::Uuid> {
        self.reader
            .members
            .iter()
            .filter_map(|member| self.reader.sheet(&member.id))
            .map(|record| record.definition.splat_id)
            .chain(self.by_hand.members().iter().map(|member| member.id))
            .collect()
    }
    /// The party has members to show, of either source.
    pub fn has_members(&self) -> bool {
        !self.reader.members.is_empty() || !self.by_hand.members().is_empty()
    }

    /// What the glances are worked out from, by revision: the members and their sheets, and
    /// tonight's fights. With the run's party and the account's connection, a cache of the
    /// glances (the DM screen's party tile) is kept while these stand.
    pub fn glance_revisions(
        &self,
    ) -> (
        crate::design::memo::Revision,
        crate::design::memo::Revision,
        crate::design::memo::Revision,
    ) {
        (
            self.reader.revision.revision(),
            self.tonight.revision(),
            self.by_hand.revision(),
        )
    }

    /// An open fight takes precedence over the session, then the sheet.
    pub fn glances(
        &self,
        run: &std::collections::BTreeMap<uuid::Uuid, FightRow>,
    ) -> Vec<crate::party_bar::Glance> {
        let mut party = self
            .reader
            .members
            .iter()
            .map(|member| {
                let record = self.reader.sheet(&member.id);
                let in_run = record.and_then(|r| run.get(&r.definition.splat_id));
                let current = record.map(|record| self.sheet_hp(run, record));
                let hp_from = current.map_or(HpFrom::Sheet, |v| v.from);
                let stat = |key| record.and_then(|r| r.stat(key));
                crate::party_bar::Glance {
                    id: member.id.clone(),
                    by_hand: false,
                    name: member.name.clone(),
                    first_name: String::new(),
                    short_name: String::new(),
                    portrait: record.and_then(|record| {
                        crate::party_sync::portrait_path(self.reader.local_scope()?, record)
                    }),
                    hp: current.and_then(|v| v.hp),
                    max_hp: current.and_then(|v| v.max),
                    temp: current.map_or(0, |v| v.temp),
                    ac: stat("armor_class"),
                    perception: stat("passive_perception"),
                    insight: stat("passive_insight"),
                    investigation: stat("passive_investigation"),
                    spell_dc: record.and_then(spell_dc),
                    conditions: in_run.map_or_else(
                        || record.map_or_else(Vec::new, sheet_labels),
                        |row| row.conditions.clone(),
                    ),
                    hp_from,
                    fight_name: current
                        .filter(|v| v.from == HpFrom::Tonight)
                        .and_then(|v| v.source)
                        .map(str::to_owned),
                }
            })
            .chain(self.by_hand.members().iter().map(|member| {
                let facts = &member.facts;
                let in_run = run.get(&member.id);
                let current = self.current_hp(run, member.id, facts.max_hp, facts.max_hp, 0);
                crate::party_bar::Glance {
                    id: member.id.to_string(),
                    by_hand: true,
                    name: facts.name.clone(),
                    first_name: String::new(),
                    short_name: String::new(),
                    portrait: member.portrait.clone(),
                    hp: current.hp,
                    max_hp: current.max,
                    temp: current.temp,
                    ac: facts.armor_class,
                    perception: facts.perception,
                    insight: facts.insight,
                    investigation: facts.investigation,
                    spell_dc: None,
                    conditions: in_run.map_or_else(Vec::new, |row| row.conditions.clone()),
                    hp_from: current.from,
                    fight_name: (current.from == HpFrom::Tonight)
                        .then_some(current.source)
                        .flatten()
                        .map(str::to_owned),
                }
            }))
            .collect::<Vec<_>>();
        crate::party_bar::Glance::shorten_names(&mut party);
        party
    }

    /// Where the bar's numbers come from, as a status.
    /// The strongest source any member's HP has (`Glance::hp_from`); when the members' sources
    /// differ, the words say so, and each member's hover says its own.
    pub fn glance_source(&self, glances: &[crate::party_bar::Glance]) -> crate::party_bar::Source {
        let c = colors();
        let strongest = glances.iter().map(|glance| glance.hp_from).min();
        let mixed = glances
            .iter()
            .any(|glance| Some(glance.hp_from) != strongest);
        let has = |source| glances.iter().any(|glance| glance.hp_from == source);
        let hand_hp = glances
            .iter()
            .any(|g| g.by_hand && g.hp_from == HpFrom::Sheet);
        let varied = hand_hp
            && glances
                .iter()
                .any(|g| !g.by_hand || g.hp_from != HpFrom::Sheet);
        let mut fights = glances.iter().filter_map(|g| g.fight_name.as_deref());
        let first = fights.next();
        let different_fights = fights.any(|name| Some(name) != first);
        if varied
            || different_fights
            || has(HpFrom::LongRest)
            || (strongest == Some(HpFrom::Fight) && has(HpFrom::Tonight))
        {
            let mixed = mixed || varied || different_fights;
            return crate::party_bar::Source {
                icon: if mixed {
                    icons::PARTY
                } else {
                    icons::LONG_REST
                },
                word: if mixed {
                    "HP sources vary by character".to_owned()
                } else {
                    "After the long rest".to_owned()
                },
                compact: None,
                short: if mixed { "Mixed HP" } else { "Long rest" },
                color: c.muted,
            };
        }
        if strongest == Some(HpFrom::Fight) {
            return crate::party_bar::Source {
                icon: icons::RUN,
                word: if mixed {
                    "From the open fight, else as each sheet says".to_owned()
                } else {
                    "From the open fight".to_owned()
                },
                compact: None,
                short: if mixed {
                    "Fight and sheets"
                } else {
                    "This fight"
                },
                color: c.muted,
            };
        }
        if strongest == Some(HpFrom::Tonight)
            && let Some(name) = first
        {
            return crate::party_bar::Source {
                icon: icons::ENCOUNTERS,
                word: if mixed {
                    format!("After {name}, else as each sheet says")
                } else {
                    format!("After {name}")
                },
                compact: None,
                short: if mixed {
                    "Fights and sheets"
                } else {
                    "Last fight"
                },
                color: c.muted,
            };
        }
        match glances
            .iter()
            .filter(|g| !g.by_hand)
            .filter_map(|g| self.most_recent_sheet(&g.id))
            .min_by_key(|record| record.source.fetched_at)
        {
            Some(oldest) => {
                let fresh = freshness(oldest, self.connected);
                crate::party_bar::Source {
                    icon: fresh.icon,
                    word: format!("Oldest sheet read {}", record_age(oldest)),
                    compact: Some(format!(
                        "Sheets · {}",
                        compact_age(
                            crate::hermetic::now().saturating_sub(oldest.source.fetched_at)
                        )
                    )),
                    short: "Sheets",
                    color: fresh.color,
                }
            }
            None if !self.by_hand.members().is_empty() => crate::party_bar::Source {
                icon: icons::PARTY,
                word: "From the Party page".to_owned(),
                compact: None,
                short: "Party page",
                color: c.muted,
            },
            None => crate::party_bar::Source {
                icon: icons::WARN,
                word: "No sheets yet".to_owned(),
                compact: None,
                short: "No sheets",
                color: c.muted,
            },
        }
    }

    /// The linked selection on the Party page. A manual form hides the linked sheet
    /// without changing the member whose sync may still have work to finish.
    pub fn selected_sheet(&self) -> Option<&str> {
        self.reader
            .selected
            .as_deref()
            .filter(|_| self.by_hand.form.is_none() && !self.reader.members.is_empty())
    }

    /// Open this member the next time the page shows: a member made by hand by its id, a
    /// linked member's sheet by its D&D Beyond id.
    pub fn choose(&mut self, id: String) {
        // Unsaved values in the form of a member made by hand stay until Save or Discard.
        if !self.by_hand.may_leave() {
            return;
        }
        if let Some(local) = self.campaign {
            self.opened.insert(local, id.clone());
        }
        match id
            .parse::<uuid::Uuid>()
            .ok()
            .filter(|id| self.by_hand.member(*id).is_some())
        {
            Some(id) => self.by_hand.select(id),
            None => {
                self.by_hand.selected = None;
                self.by_hand.form = None;
                self.reader.select(id);
            }
        }
    }

    /// A successful first save also opens that character.
    pub fn save_character(&mut self) {
        self.by_hand.save();
        if let (Some(local), Some(id)) = (self.campaign, self.by_hand.selected)
            && !self.by_hand.dirty()
        {
            self.opened.insert(local, id.to_string());
        }
    }
}

/// What the row and side panel know now. A run's values outrank a stored sheet's.
pub struct LiveValues {
    pub hp: Option<i64>,
    pub max_hp: Option<i64>,
    pub temporary_hp: i64,
    pub conditions: Vec<Condition>,
    pub death_saves: splat::character::DeathSaves,
    /// The run already drew its editable block above this page.
    pub death_saves_shown: bool,
}

/// Sync stops only when the connection ends, and starts again when it comes back.
const SYNC_STOPPED: design::outcome::Sentence = crate::sentence!(
    "Combat sync stopped when the connection to D&D Beyond ended. Changes not yet sent did not reach D&D Beyond. Connect in Settings, and sync starts again."
);

/// Combat sync stopped. It waits for the DM to connect, and the rail marks it on every page as a
/// warning, so every place that says it is a warning (R41). This is the one value that the
/// Party footer and the rail read.
pub struct SyncStopped;

impl SyncStopped {
    /// The tone of every place that says it.
    const TONE: design::Tone = design::Tone::Warning;

    /// The Party footer's notice, in its tone.
    pub fn notice<A>() -> design::outcome::Notice<A> {
        match Self::TONE {
            design::Tone::Warning => design::outcome::Notice::warning(SYNC_STOPPED),
            _ => design::outcome::Notice::new(SYNC_STOPPED),
        }
    }

    /// The rail mark's hover: sync starts again by itself once the DM connects, so it asks for
    /// that step only.
    pub fn hover() -> &'static str {
        "Party sync stopped when D&D Beyond disconnected. Connect, and it starts again."
    }

    /// The rail's mark, a link to Party, in its tone.
    pub fn rail() -> Status<'static> {
        Status {
            icon: icons::SYNC_OFF,
            word: "Sync stopped",
            color: match Self::TONE {
                design::Tone::Warning => colors().result.warning,
                _ => colors().result.info,
            },
        }
    }
}

/// What a sheet says a character has left, for a DM who plans an encounter around it.
#[derive(Default)]
pub struct SheetNow {
    hp: i64,
    max_hp: i64,
    temporary_hp: i64,
    armor_class: Option<i64>,
    conditions: Vec<String>,
    /// By level. Ordinary and pact slots each have a line.
    slots: Vec<SlotsLeft>,
}
struct SlotsLeft {
    level: i64,
    left: i64,
    max: i64,
}
impl SheetNow {
    pub fn of(record: &EntitySnapshot) -> Self {
        let mut slots: Vec<_> = record
            .definition
            .splat_resources
            .iter()
            .filter(|(_, pool)| pool.kind.as_deref() == Some("spell_slot"))
            .map(|(key, pool)| SlotsLeft {
                level: pool.level.unwrap_or(0),
                left: *record.initial.resources.get(key).unwrap_or(&pool.max),
                max: pool.max,
            })
            .collect();
        slots.sort_unstable_by_key(|slot| (slot.level, slot.left, slot.max));
        Self {
            hp: record.initial.hp,
            max_hp: record.stat("max_hp").unwrap_or(record.initial.hp),
            temporary_hp: record.initial.temporary_hp,
            armor_class: record.stat("armor_class"),
            conditions: sheet_conditions(record),
            slots,
        }
    }
    /// One row of the roster. A word goes with the number, so that it is not only a number.
    pub fn line(&self) -> String {
        let mut parts = vec![format!(
            "HP {}",
            crate::combat_sync::fraction(self.hp, self.max_hp)
        )];
        match design::hp_state(Some(self.hp), Some(self.max_hp)) {
            design::HpState::Zero => parts.push("0 HP".to_owned()),
            design::HpState::Bloodied => parts.push("Bloodied".to_owned()),
            _ => {}
        }
        if self.temporary_hp > 0 {
            parts.push(format!("Temp {}", self.temporary_hp));
        }
        if let Some(ac) = self.armor_class {
            parts.push(format!("AC {ac}"));
        }
        parts.extend(self.conditions.iter().cloned());
        if !self.slots.is_empty() {
            let slots: Vec<_> = self
                .slots
                .iter()
                .map(|slot| {
                    format!(
                        "L{} {}",
                        slot.level,
                        crate::combat_sync::fraction(slot.left, slot.max)
                    )
                })
                .collect();
            parts.push(format!("Slots {}", slots.join(", ")));
        }
        parts.join(" · ")
    }
}

/// The party together, as the roster has it. With no sheet to go on, there is no line.
pub fn party_line(sheets: &[&EntitySnapshot], connected: bool) -> Option<String> {
    let oldest = sheets
        .iter()
        .min_by_key(|record| record.source.fetched_at)?;
    let now: Vec<SheetNow> = sheets.iter().map(|record| SheetNow::of(record)).collect();
    let mut parts = vec![format!(
        "Saved sheets · HP {}",
        crate::combat_sync::fraction(
            now.iter().map(|sheet| sheet.hp).sum::<i64>(),
            now.iter().map(|sheet| sheet.max_hp).sum::<i64>(),
        ),
    )];
    let slots = now.iter().flat_map(|sheet| &sheet.slots);
    let (left, max) = slots.fold((0, 0), |(left, max), slot| {
        (left + slot.left, max + slot.max)
    });
    if max > 0 {
        parts.push(format!("Slots {}", crate::combat_sync::fraction(left, max)));
    }
    parts.push(freshness(oldest, connected).word);
    Some(parts.join(" · "))
}

/// How old a sheet is, as a status with words.
pub struct Freshness {
    pub word: String,
    pub icon: &'static str,
    pub color: crate::design::Color,
}

pub fn freshness(record: &EntitySnapshot, connected: bool) -> Freshness {
    let age = record_age(record);
    let c = colors().connection;
    if connected {
        Freshness {
            word: format!("Connected · Last read {age}"),
            icon: icons::ONLINE,
            color: c.connected,
        }
    } else {
        Freshness {
            word: format!("Not connected · Last read {age}"),
            icon: icons::OFFLINE,
            color: c.offline,
        }
    }
}

pub fn record_age(record: &EntitySnapshot) -> String {
    fetch_age(crate::hermetic::now().saturating_sub(record.source.fetched_at))
}

pub const SHEET_PORTRAIT: f32 = 56.0;

/// The conditions a sheet names, as a run's entries: labels, with no count.
pub fn sheet_labels(record: &EntitySnapshot) -> Vec<Condition> {
    sheet_conditions(record)
        .into_iter()
        .map(Condition::Label)
        .collect()
}

/// The conditions a sheet names.
pub fn sheet_conditions(record: &EntitySnapshot) -> Vec<String> {
    record
        .initial
        .conditions
        .iter()
        .filter_map(|condition| condition["name"].as_str().map(str::to_owned))
        .collect()
}

/// The highest spell save DC on a sheet, for a caster.
pub fn spell_dc(record: &EntitySnapshot) -> Option<i64> {
    array(&record.character.casting["saveDcs"])
        .iter()
        .filter_map(|value| value["value"].as_i64())
        .max()
}

pub fn has_spells(record: &EntitySnapshot) -> bool {
    let d = &record.source.raw;
    d["spells"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .any(|v| !array(v).is_empty())
        || array(&d["classSpells"])
            .iter()
            .any(|class| !array(&class["spells"]).is_empty())
}

/// The sheet page with background, details, characteristics, notes and companions.
pub const BACKGROUND_PAGE: usize = 5;
/// The sheet's pages, for Party and the run's side panel. Each index is its place in this list.
pub const SHEET_PAGES: [(usize, &str); 6] = [
    (0, "Overview"),
    (1, "Actions"),
    (2, "Spells"),
    (3, "Equipment"),
    (4, "Features"),
    (BACKGROUND_PAGE, "Background"),
];

/// Compare the sheet with the SRD rules. D&D Beyond stays the source of truth.
pub fn fetch_age(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        86400..172800 => "1 day ago".into(),
        _ => format!("{} days ago", seconds / 86400),
    }
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("—")
}
pub fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn compact_age(seconds: u64) -> String {
    match seconds {
        0..60 => "now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

/// `DEX` or `dexterity` as the book names it.
fn ability_name(short: &str) -> Option<&'static str> {
    splat::content::dice_text::ABILITIES
        .into_iter()
        .find(|name| short.len() >= 3 && name.to_lowercase().starts_with(&short.to_lowercase()))
}

pub fn val(record: &EntitySnapshot, key: &str) -> String {
    record
        .stat(key)
        .map(|n| n.to_string())
        .unwrap_or("—".into())
}
pub fn signed(record: &EntitySnapshot, key: &str) -> String {
    record.stat(key).map(design::signed).unwrap_or("—".into())
}
pub fn skill_order(record: &EntitySnapshot) -> Vec<usize> {
    let mut order: Vec<_> = (0..record.character.skills.len()).collect();
    order.sort_by(|&a, &b| {
        record.character.skills[a]
            .name
            .cmp(&record.character.skills[b].name)
    });
    order
}
pub fn overview_death_saves(record: &EntitySnapshot, live: Option<&LiveValues>) -> Option<String> {
    if live.is_some_and(|values| values.death_saves_shown) {
        return None;
    }
    let saves = live.map_or(&record.initial.death_saves, |values| &values.death_saves);
    Some(format!(
        "{} {} · {} {}",
        saves.successes,
        if saves.successes == 1 {
            "success"
        } else {
            "successes"
        },
        saves.failures,
        if saves.failures == 1 {
            "failure"
        } else {
            "failures"
        }
    ))
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SheetEntry {
    pub name: String,
    pub meta: String,
    pub body: SheetBody,
    pub level: Option<u64>,
    pub preparation: Option<Preparation>,
    ritual: bool,
    /// Position in sheet_chips, paired before search or grouping changes either list.
    pub attack: Option<usize>,
}

/// Exact filters take precedence over a mention in a name or description.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpellFilter {
    Prepared,
    Preparation(Preparation),
    Ritual,
    Concentration,
}

impl SpellFilter {
    pub const CHOICES: [(&'static str, Option<Self>); 7] = [
        ("All spells", None),
        ("Prepared", Some(Self::Prepared)),
        (
            "Always prepared",
            Some(Self::Preparation(Preparation::Always)),
        ),
        (
            "Not prepared",
            Some(Self::Preparation(Preparation::Unprepared)),
        ),
        (
            "Preparation unknown",
            Some(Self::Preparation(Preparation::Unknown)),
        ),
        ("Ritual", Some(Self::Ritual)),
        ("Concentration", Some(Self::Concentration)),
    ];

    pub fn parse(search: &str) -> Option<Self> {
        match search.trim() {
            "unprepared" => Some(Self::Preparation(Preparation::Unprepared)),
            "unknown" => Some(Self::Preparation(Preparation::Unknown)),
            words => {
                Self::CHOICES
                    .into_iter()
                    .find(|(label, _)| label.eq_ignore_ascii_case(words))?
                    .1
            }
        }
    }

    pub fn matches(self, entry: &SheetEntry) -> bool {
        match self {
            Self::Prepared => matches!(
                entry.preparation,
                Some(Preparation::Prepared | Preparation::Always)
            ),
            Self::Preparation(state) => entry.preparation == Some(state),
            Self::Ritual => entry.ritual,
            Self::Concentration => entry.matching_fact("concentration").is_some(),
        }
    }
}

impl SheetEntry {
    /// Match the words the spell actually prints, including the label and any material.
    /// The bare Concentration filter selects spells that require it.
    pub fn matching_fact(&self, search: &str) -> Option<String> {
        let SheetBody::Spell(spell) = &self.body else {
            return None;
        };
        if search.is_empty() {
            return None;
        }
        let filter = SpellFilter::parse(search);
        spell.facts.iter().find_map(|(label, value)| {
            if matches!(filter, Some(SpellFilter::Concentration)) {
                return (label == "Concentration" && value == "Yes").then(|| label.clone());
            }
            if matches!(filter, Some(SpellFilter::Ritual))
                && (!self.ritual || label != "Casting time")
            {
                return None;
            }
            let words = design::fact::words(label, [value]);
            words.to_lowercase().contains(search).then_some(words)
        })
    }

    /// An open spell already shows all its casting facts. Keep preparation on
    /// its control. A closed cantrip only needs the fact that matched a search.
    pub fn heading(&self, open: bool, matched: Option<String>) -> Option<String> {
        if matches!(self.body, SheetBody::Spell(_)) {
            if open {
                return self
                    .preparation
                    .and_then(Preparation::label)
                    .map(str::to_owned);
            }
            if self.level == Some(0) || self.meta.is_empty() {
                return matched;
            }
            if let Some(fact) = matched
                && !self.meta.contains(&fact)
            {
                return Some(format!("{} · {fact}", self.meta));
            }
        }
        (!self.meta.is_empty()).then(|| self.meta.clone())
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum SheetBody {
    Prose(String),
    Spell(Arc<SpellDisplay>),
}

impl SheetBody {
    pub fn words(&self) -> &str {
        match self {
            Self::Prose(words) => words,
            Self::Spell(display) => &display.description,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preparation {
    Prepared,
    Always,
    Unprepared,
    Unknown,
}

impl Preparation {
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Always => Some("Always prepared"),
            Self::Unprepared => Some("Not prepared"),
            Self::Unknown => Some("Preparation unknown"),
            Self::Prepared => None,
        }
    }

    fn of(spell: &Value) -> Self {
        if spell["alwaysPrepared"] == true {
            Self::Always
        } else {
            match spell["prepared"].as_bool() {
                Some(true) => Self::Prepared,
                Some(false) => Self::Unprepared,
                None => Self::Unknown,
            }
        }
    }
}

/// Imported HTML is never loaded. Keep the words of links and the formatting of
/// lists, emphasis and tables. A custom spell may already be written in Markdown.
fn spell_markdown(description: &str) -> Arc<str> {
    if !description.contains('<') {
        return description.into();
    }
    htmd::HtmlToMarkdown::builder()
        .skip_tags(vec!["head", "script", "style", "img", "svg", "iframe"])
        .add_handler(
            vec!["a"],
            |handlers: &dyn htmd::element_handler::Handlers,
             element: &htmd::element_handler::Element| {
                Some(handlers.walk_children(element.node, element.context))
            },
        )
        .build()
        .convert(description)
        .unwrap_or_else(|_| splat::character::description_text(description))
        .into()
}

/// The same provider fields make the Library's imported note and the live sheet.
/// The short line is for finding or choosing a spell. Its body keeps all the facts.
fn sheet_spell(
    grant: &Value,
    def: &Value,
    desc: &str,
    extra: &mut Vec<String>,
) -> Arc<SpellDisplay> {
    let mut fields = splat::character::spell_casting(def);
    // A partial sheet has no answer for this fact. Only show an explicit yes or no.
    fields["concentration"] = def["concentration"].clone();
    if fields["casting_time"]["amount"].is_u64() && fields["casting_time"]["unit"].is_null() {
        fields["casting_time"]["unit"] = "(see description)".into();
    }
    if fields["range"]["feet"] == 0 {
        // Zero is a placeholder. Keep a named origin like Touch, or let the
        // matching attack supply the distance when the spell gives none.
        fields["range"]["feet"] = Value::Null;
    }
    let ritual_only = grant["castOnlyAsRitual"] == true;
    if ritual_only {
        fields["ritual"] = false.into();
    }
    let casting = serde_yaml_ng::to_value(fields).expect("spell fields are JSON values");
    let mut display = SpellDisplay::from_casting(&casting, spell_markdown(desc));
    // The same definition can be granted twice with different casting rules.
    // Keep the printed level and time separate from this copy's requirements.
    if ritual_only {
        let time = display
            .facts
            .iter()
            .position(|(key, _)| key == "Casting time");
        if let Some(at) = time {
            display.facts[at].0 = "Base casting time".into();
        }
        display.facts.insert(
            time.unwrap_or(display.facts.len()),
            ("Casting time".into(), "Ritual only".into()),
        );
    }
    if let Some(level) = grant["castAtLevel"].as_u64()
        && level > 0
        && Some(level) != def["level"].as_u64()
    {
        display
            .facts
            .push(("Cast at level".into(), level.to_string()));
    }
    if let Some(dc) = grant["overrideSaveDc"].as_u64().filter(|dc| *dc > 0) {
        display.facts.push(("Save DC".into(), dc.to_string()));
    }
    if let Some(words) = grant["restriction"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        display.facts.push(("Restriction".into(), words.into()));
    }
    if let Some(dice) = def["damage"]["diceString"]
        .as_str()
        .filter(|s| !s.is_empty())
    {
        display.facts.push(("Printed damage".into(), dice.into()));
    }
    for (label, value) in &display.facts {
        match label.as_str() {
            "Range" | "Casting time" | "Cast at level" | "Save DC" | "Printed damage" => {
                extra.push(format!("{label}: {value}"))
            }
            "Concentration" if value == "Yes" => extra.push(label.clone()),
            _ => {}
        }
    }
    Arc::new(display)
}

pub fn sheet_entries(record: &EntitySnapshot, page: usize) -> Vec<SheetEntry> {
    let d = &record.source.raw;
    let mut entries = Vec::<SheetEntry>::new();
    let mut add = |v: &Value, source: &str| {
        let def = if v["definition"].is_object() {
            &v["definition"]
        } else {
            v
        };
        let Some(name) = def["name"].as_str() else {
            return;
        };
        let desc = if page == 2 {
            splat::character::spell_description(def)
        } else {
            def["description"]
                .as_str()
                .or_else(|| def["snippet"].as_str())
        }
        .unwrap_or("No description supplied.");
        let source = match source {
            "race" => "Species",
            "class" => "Class",
            "feat" => "Feat",
            other => other,
        };
        let preparation = (page == 2 && def["level"] != 0).then(|| Preparation::of(v));
        let meta = match page {
            3 => format!(
                "Qty {} · {}{}",
                v["quantity"].as_u64().unwrap_or(1),
                if v["equipped"] == true {
                    "Equipped"
                } else {
                    "Carried"
                },
                if v["isAttuned"] == true {
                    " · Attuned"
                } else {
                    ""
                }
            ),
            2 => preparation
                .and_then(Preparation::label)
                .unwrap_or_default()
                .into(),
            _ => source.into(),
        };
        let mut extra = Vec::new();
        if !meta.is_empty() {
            extra.push(meta);
        }
        let body = if page == 2 {
            SheetBody::Spell(sheet_spell(v, def, desc, &mut extra))
        } else {
            if let Some(dice) = def["damage"]["diceString"].as_str() {
                extra.push(format!("Printed damage: {dice}"));
            }
            if let Some(ac) = def["armorClass"].as_u64() {
                extra.push(format!("Armor value: {ac}"));
            }
            SheetBody::Prose(splat::character::description_text(desc))
        };
        entries.push(SheetEntry {
            name: name.into(),
            meta: extra.join(" · "),
            body,
            level: def["level"].as_u64(),
            preparation,
            ritual: page == 2 && (def["ritual"] == true || v["castOnlyAsRitual"] == true),
            attack: None,
        });
    };
    match page {
        0 | BACKGROUND_PAGE => {}
        1 => {
            for (source, values) in d["actions"].as_object().into_iter().flat_map(|o| o.iter()) {
                for v in array(values) {
                    add(v, source);
                }
            }
            for v in array(&d["customActions"]) {
                add(v, "Custom action");
            }
        }
        2 => {
            for (source, values) in d["spells"].as_object().into_iter().flat_map(|o| o.iter()) {
                for v in array(values) {
                    add(v, source);
                }
            }
            for class in array(&d["classSpells"]) {
                for v in array(&class["spells"]) {
                    add(v, "Class spell");
                }
            }
        }
        3 => {
            for v in array(&d["inventory"]) {
                add(v, "");
            }
            for v in array(&d["customItems"]) {
                add(v, "Custom item");
            }
        }
        _ => {
            for v in array(&d["race"]["racialTraits"]) {
                add(v, "Species");
            }
            for class in array(&d["classes"]) {
                for v in array(&class["classFeatures"]) {
                    if v["definition"]["requiredLevel"].as_u64().unwrap_or(0)
                        <= class["level"].as_u64().unwrap_or(0)
                    {
                        add(v, text(&class["definition"]["name"]));
                    }
                }
            }
            for v in array(&d["feats"]) {
                add(v, "Feat");
            }
        }
    }
    if page == 4
        && let (_, Some((_, feature))) = splat::character::profile::background(d)
    {
        entries.push(SheetEntry {
            name: feature.name,
            meta: "Background".into(),
            body: SheetBody::Prose(feature.description),
            level: None,
            preparation: None,
            ritual: false,
            attack: None,
        });
    }
    if page == 2 {
        // Remove duplicate grants before consuming attacks in sheet order.
        let mut seen = std::collections::HashSet::new();
        entries.retain(|entry| seen.insert(entry.clone()));
        pair_attacks(record, &mut entries);
        entries.sort_by(|a, b| a.level.cmp(&b.level).then_with(|| a.name.cmp(&b.name)));
    } else {
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        if page != 3 && page != 1 {
            entries.dedup();
        }
    }
    entries
}

/// An attack's damage as the sheet prints it: `1d4+3`, or a fixed number.
fn attack_damage(attack: &Value) -> String {
    let value = &attack["damage"]["value"];
    if let Some(n) = value.as_i64() {
        return n.to_string();
    }
    format!(
        "{}{}",
        text(&value["diceString"]),
        value["fixedValue"]
            .as_i64()
            .filter(|n| *n != 0)
            .map(|n| format!("{n:+}"))
            .unwrap_or_default()
    )
}

/// One attack as an action: its bonus with its damage, or its save DC, or its damage alone.
fn attack_chip(attack: &Value) -> Option<Chip> {
    let name = text(&attack["name"]).to_owned();
    let kind = text(&attack["damage"]["type"]);
    let mut words = format!("{name} · {} {kind}", attack_damage(attack));
    // Where it lands, as a stat block says it, so the tile shows it as other tiles do.
    if let Some((label, distance)) = attack_reach(attack) {
        words.push_str(&format!(". {label} {distance}."));
    }
    let parts: Vec<DamagePart> = attack["damage"]["value"]["diceString"]
        .as_str()
        .filter(|_| attack["damage"]["value"].as_i64().is_none())
        .map(|_| DamagePart {
            dice: splat::content::dice_text::plain_dice(&attack_damage(attack)),
            kind: (!kind.is_empty()).then(|| design::reader::human_label(kind)),
            when: None,
        })
        .into_iter()
        .collect();
    let link = if let Some(bonus) = attack["toHit"].as_i64() {
        RollLink::D20 {
            what: D20::Attack,
            bonus,
            label: name,
            damage: parts,
        }
    } else if let (Some(dc), Some(ability)) = (
        attack["saveInfo"]["value"].as_i64(),
        ability_name(text(&attack["saveInfo"]["label"])),
    ) {
        RollLink::SaveDc {
            label: name,
            ability: ability.to_owned(),
            dc,
            success: splat::content::dice_text::OnSave::Unknown,
            damage: parts,
        }
    } else if !parts.is_empty() {
        RollLink::Damage { label: name, parts }
    } else {
        return None;
    };
    Chip::new(link, words)
}

/// Where a sheet's attack lands, in a stat block's words: `Reach 5 ft` or `Range 80/320 ft`.
/// `None` when the sheet gives no distance.
fn attack_reach(attack: &Value) -> Option<(&'static str, String)> {
    let range = &attack["range"];
    let feet = range["value"].as_u64().filter(|feet| *feet > 0)?;
    let reach = range["label"].as_str() == Some("Reach")
        || range["origin"]
            .as_str()
            .is_some_and(|origin| origin == "Melee");
    Some(
        match range["longRangeValue"].as_u64().filter(|long| *long > feet) {
            Some(long) if !reach => ("Range", format!("{feet}/{long} ft")),
            _ if reach => ("Reach", format!("{feet} ft")),
            _ => ("Range", format!("{feet} ft")),
        },
    )
}

/// Only attacks with a roll or save have an action in Run. Keep that order for Party too.
fn attacks(record: &EntitySnapshot) -> impl Iterator<Item = (Chip, &Value)> {
    record
        .character
        .attacks
        .iter()
        .filter_map(|raw| Some((attack_chip(raw)?, raw)))
}

/// Take each matching attack once, including duplicates. The card, open spell
/// and linked sheet all use these same facts, even after filtering the list.
fn pair_attacks(record: &EntitySnapshot, entries: &mut [SheetEntry]) {
    let mut by_name = std::collections::HashMap::<_, std::collections::VecDeque<_>>::new();
    for (at, (chip, raw)) in attacks(record).enumerate() {
        by_name
            .entry(crate::rolls::link_label(&chip.link).to_lowercase())
            .or_default()
            .push_back((at, raw));
    }
    for entry in entries {
        let SheetBody::Spell(display) = &mut entry.body else {
            continue;
        };
        let Some((at, raw)) = by_name
            .get_mut(&entry.name.to_lowercase())
            .and_then(|queue| queue.pop_front())
        else {
            continue;
        };
        entry.attack = Some(at);
        if let Some((label, distance)) = attack_reach(raw)
            && !display
                .facts
                .iter()
                .any(|(key, _)| matches!(key.as_str(), "Range" | "Reach"))
        {
            Arc::make_mut(display).facts.push((label.into(), distance));
        }
    }
}

/// A character's actions, from its sheet's attacks.
pub fn sheet_chips(record: &EntitySnapshot) -> Vec<Chip> {
    attacks(record)
        .enumerate()
        .map(|(at, (mut chip, _))| {
            chip.spell_occurrence = Some(sheet_occurrence(at));
            chip
        })
        .collect()
}

// Unlike a stat block, a sheet has one flat list of actions. Use the same
// position as pair_attacks, even for two spells with the same name.
fn sheet_occurrence(item: usize) -> SpellOccurrence {
    SpellOccurrence {
        paragraph: 0,
        line: 0,
        item,
    }
}

/// Resolve the spell when the DM arms the action, never on a frame.
pub fn sheet_concentration(record: &EntitySnapshot, occurrence: SpellOccurrence) -> bool {
    sheet_entries(record, 2).iter().any(|entry| {
        entry.attack.map(sheet_occurrence) == Some(occurrence)
            && SpellFilter::Concentration.matches(entry)
    })
}

/// A UTC date and time, so two runs saved on one day can be told apart.
pub fn calendar_time(seconds: u64) -> String {
    format!(
        "{} {:02}:{:02}",
        splat_content_ui::roster::calendar_date(seconds),
        (seconds / 3600) % 24,
        (seconds / 60) % 60
    )
}

#[cfg(test)]
mod sheet_now_tests {
    use super::{EntitySnapshot, SheetNow, SlotsLeft, party_line};
    use serde_json::json;

    #[test]
    fn overview_death_saves_covers_live_stored_hidden_and_all_counts() {
        for successes in 0..=2 {
            for failures in 0..=2 {
                let expected = format!(
                    "{successes} {} · {failures} {}",
                    if successes == 1 {
                        "success"
                    } else {
                        "successes"
                    },
                    if failures == 1 { "failure" } else { "failures" }
                );
                let mut stored = wizard(0);
                stored.initial.death_saves = splat::character::DeathSaves {
                    successes,
                    failures,
                };
                assert_eq!(
                    super::overview_death_saves(&stored, None),
                    Some(expected.clone())
                );
                let mut live = super::LiveValues {
                    hp: Some(1),
                    max_hp: Some(25),
                    temporary_hp: 0,
                    conditions: vec![],
                    death_saves: stored.initial.death_saves.clone(),
                    death_saves_shown: false,
                };
                stored.initial.death_saves.successes = 3;
                stored.initial.death_saves.failures = 3;
                assert_eq!(
                    super::overview_death_saves(&stored, Some(&live)),
                    Some(expected)
                );
                live.hp = Some(0);
                live.death_saves_shown = true;
                assert_eq!(super::overview_death_saves(&stored, Some(&live)), None);
            }
        }
    }

    #[test]
    fn negative_sheet_modifier_uses_true_minus() {
        let mut record = wizard(0);
        record
            .definition
            .splat_stats
            .get_mut("charisma_modifier")
            .unwrap()
            .value = -1;
        assert_eq!(super::signed(&record, "charisma_modifier"), "−1");
    }

    #[test]
    fn overview_skills_are_alphabetical_before_filling_columns() {
        let record = wizard(0);
        let order = super::skill_order(&record);
        let names: Vec<_> = order
            .iter()
            .map(|&at| record.character.skills[at].name.as_str())
            .collect();
        assert_eq!(&names[..3], ["Acrobatics", "Animal Handling", "Arcana"]);
        assert_eq!(names.last(), Some(&"Survival"));
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    }

    fn wizard(fetched: u64) -> EntitySnapshot {
        wizard_with(fetched, json!({}))
    }

    /// `wizard`, with `extra`'s keys added to its computed sheet.
    fn wizard_with(fetched: u64, extra: serde_json::Value) -> EntitySnapshot {
        let abilities: Vec<_> = ["str", "dex", "con", "int", "wis", "cha"]
            .iter()
            .map(|name| json!({"name": name, "score": 14, "modifier": 2, "save": 4}))
            .collect();
        let skills: Vec<_> = [
            "Athletics", "Acrobatics", "Sleight of Hand", "Stealth", "Arcana", "History",
            "Investigation", "Nature", "Religion", "Animal Handling", "Insight", "Medicine",
            "Perception", "Survival", "Deception", "Intimidation", "Performance", "Persuasion",
        ]
        .iter()
        .map(|name| json!({"name": name, "modifier": 5, "isProficient": true, "isExpert": false, "isHalfProficient": false, "isAdvantage": false, "isDisadvantage": false}))
        .collect();
        let mut computed = json!({"characterId": 123, "name": "Example", "campaign": {"id": 456}, "level": 1, "armorClass": 19, "proficiencyBonus": 2, "initiativeBonus": 7, "passivePerception": 15, "passiveInsight": 12, "passiveInvestigation": 13, "abilities": abilities, "skills": skills, "hitPointInfo": {"maximum": 25, "current": 17, "temp": 4}, "deathSaveInfo": {"successCount": 0, "failCount": 0}, "speeds": [{"name": "Walking", "distance": 40}], "race": {"name": "Goblin"}, "classes": [], "attacks": [], "castingInfo": {"saveDcs": []}, "conditions": [{"name": "Poisoned"}], "inspiration": false});
        if let (Some(computed), Some(extra)) = (computed.as_object_mut(), extra.as_object()) {
            computed.extend(extra.clone());
        }
        EntitySnapshot::from_beyond(
            json!({"id": 123, "name": "Example", "campaign": {"id": 456}, "race": {"sizeId": 3, "creatureTypeId": 11}, "classes": [{"id": 8, "level": 1, "hitDiceUsed": 0, "definition": {"name": "Wizard", "spellRules": {"levelSpellSlots": [[], [2]]}}}], "spellSlots": [{"level": 1, "used": 1}], "notes": {"otherNotes": ""}}),
            computed,
            "456",
            "123",
            fetched,
            fetched,
        )
        .unwrap()
    }

    #[test]
    fn sheet_spells_keep_their_own_facts_and_formatted_text() {
        let mut record = wizard(10);
        record.source.raw["spells"] = json!({"class": [
            {"prepared": false, "definition": {
                "name": "Mark", "level": 1, "school": "illusion", "components": [1, 2, 3],
                "componentsDescription": "ink", "range": {"rangeValue": 0, "origin": "Touch"},
                "activation": {"activationType": 3, "activationTime": 1}, "ritual": true,
                "duration": {"durationInterval": 1, "durationUnit": "Hour"},
                "description": "<p><strong>Magic Mark.</strong> Choose:</p><ul><li>Sun</li><li><a href='https://example.com'>Moon</a></li></ul><table><tr><th>Color</th><th>Time</th></tr><tr><td>Blue</td><td>Night</td></tr></table><script>ignore()</script>"
            }},
            {"prepared": true, "definition": {
                "name": "Mark", "level": 1, "description": "  ", "snippet": "**Wind & rain**\n\n- Mist\n- Fog",
                "ritual": true, "concentration": true
            }}
        ]});
        for feet in [60, 90] {
            record.character.attacks.push(json!({
                "name": "Mark", "toHit": 6, "range": {"value": feet}
            }));
        }
        let entries = super::sheet_entries(&record, 2);
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0].matching_fact("range").as_deref(),
            Some("Range: Touch")
        );
        assert_eq!(
            entries[1].matching_fact("range").as_deref(),
            Some("Range: 90 ft")
        );
        assert_eq!(
            entries[0].heading(true, None).as_deref(),
            Some("Not prepared")
        );
        assert_eq!(entries[1].heading(true, None), None);
        for entry in &entries {
            assert!(entry.heading(false, None).unwrap().contains("Ritual"));
            let super::SheetBody::Spell(spell) = &entry.body else {
                panic!("expected spell")
            };
            assert!(
                spell
                    .facts
                    .iter()
                    .all(|(_, value)| !value.trim().is_empty())
            );
        }
        let super::SheetBody::Spell(first) = &entries[0].body else {
            unreachable!()
        };
        for (label, value) in [
            ("Casting time", "1 bonus action or Ritual"),
            ("Components", "V, S, M (ink)"),
            ("Range", "Touch"),
            ("Duration", "1 hour"),
        ] {
            assert!(
                first.facts.contains(&(label.into(), value.into())),
                "{first:?}"
            );
        }
        for word in ["**Magic Mark.**", "Sun", "Moon", "|", "Night"] {
            assert!(first.description.contains(word), "{first:?}");
        }
        assert!(!first.description.contains("example.com"));
        assert!(!first.description.contains("ignore()"));
        assert_eq!(entries[1].body.words(), "**Wind & rain**\n\n- Mist\n- Fog");
        assert!(
            !first.facts.iter().any(|(name, _)| name == "Concentration"),
            "an omitted field is unknown"
        );
        // A display sort must not swap the attacks of two grants. Zero without
        // a named range means the sheet has no distance for this spell.
        let grants = &mut record.source.raw["spells"]["class"];
        grants[0]["definition"]["level"] = 2.into();
        grants[1]["definition"]["range"] = json!({"rangeValue": 0});
        let sorted = super::sheet_entries(&record, 2);
        assert_eq!(
            sorted[0].matching_fact("range").as_deref(),
            Some("Range: 90 ft")
        );
        assert_eq!(
            sorted[1].matching_fact("range").as_deref(),
            Some("Range: Touch")
        );
        assert_eq!(sorted[0].attack, entries[1].attack);
        assert_eq!(sorted[1].attack, entries[0].attack);
    }

    #[test]
    fn spell_grants_keep_their_own_casting_rules() {
        let mut record = wizard(10);
        let base = json!({"prepared": true, "definition": {
            "name": "Ward", "level": 1, "activation": {"activationType": 1, "activationTime": 1}
        }});
        let mut granted = base.clone();
        granted["castOnlyAsRitual"] = true.into();
        granted["castAtLevel"] = 3.into();
        granted["restriction"] = "While holding the staff".into();
        granted["overrideSaveDc"] = 15.into();
        record.source.raw["spells"] = json!({"class": [base, granted, base]});
        let copies = super::sheet_entries(&record, 2);
        assert_eq!(copies.len(), 2, "only identical copies collapse");
        let ritual = super::SpellFilter::Ritual;
        assert!(!ritual.matches(&copies[0]));
        assert!(ritual.matches(&copies[1]));
        for fact in [
            "Casting time: Ritual only",
            "Base casting time: 1 action",
            "Cast at level: 3",
            "Save DC: 15",
            "Restriction: While holding the staff",
        ] {
            assert_eq!(
                copies[1].matching_fact(&fact.to_lowercase()).as_deref(),
                Some(fact)
            );
        }
    }

    #[test]
    fn a_sheet_says_what_is_left_and_the_party_line_adds_it_up() {
        let record = wizard(10);
        assert_eq!(
            SheetNow::of(&record).line(),
            "HP 17/25 · Temp 4 · AC 19 · Poisoned · Slots L1 1/2"
        );
        let older = wizard(5);
        let line = party_line(&[&record, &older], false).unwrap();
        assert!(
            line.starts_with("Saved sheets · HP 34/50 · Slots 2/4 · Not connected"),
            "{line}"
        );
        assert_eq!(party_line(&[], true), None);
    }
    #[test]
    fn one_line_says_what_a_character_has_left() {
        let sheet = SheetNow {
            hp: 9,
            max_hp: 38,
            temporary_hp: 5,
            armor_class: Some(16),
            conditions: vec!["Poisoned".into()],
            slots: vec![
                SlotsLeft {
                    level: 1,
                    left: 2,
                    max: 4,
                },
                SlotsLeft {
                    level: 2,
                    left: 0,
                    max: 3,
                },
            ],
        };
        assert_eq!(
            sheet.line(),
            "HP 9/38 · Bloodied · Temp 5 · AC 16 · Poisoned · Slots L1 2/4, L2 0/3"
        );
        let whole = SheetNow {
            hp: 38,
            max_hp: 38,
            ..SheetNow::default()
        };
        assert_eq!(whole.line(), "HP 38/38");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// iter-20-R-FD8: a Party tile says where its attack lands, as Library and run tiles do,
    /// when the sheet gives it; a sheet without a distance keeps one line.
    #[test]
    fn a_sheets_attack_tile_says_where_it_lands() {
        let attack = |range: Value| json!({"name": "Dagger", "toHit": 6, "damage": {"value": {"diceString": "1d4", "fixedValue": 3}, "type": "Piercing"}, "range": range});
        let words = |range: Value| attack_chip(&attack(range)).unwrap().text;
        assert!(words(json!({"label": "Reach", "value": 5})).ends_with(". Reach 5 ft."));
        assert!(words(json!({"origin": "Ranged", "value": 120})).ends_with(". Range 120 ft."));
        assert!(
            words(json!({"origin": "Ranged", "value": 80, "longRangeValue": 320}))
                .ends_with(". Range 80/320 ft.")
        );
        // Must stay true: no distance, no second line, and the numbers are as before.
        for none in [Value::Null, json!({"origin": "Touch", "value": 0})] {
            let text = words(none);
            assert!(!text.contains("Reach") && !text.contains("Range"), "{text}");
            assert!(text.starts_with("Dagger · "), "{text}");
        }
    }

    /// A long rest one sheet took from the DM screen replaces that member's value from
    /// tonight's fights, and only that member's: the fight that gave it is the one the rest
    /// replaced. A later fight that gives the member a value counts again, whatever the value.
    #[test]
    fn a_rest_on_one_sheet_replaces_its_fight_value_until_a_later_fight() {
        let (mira, ash) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let (bridge, shrine) = (Uuid::from_u128(10), Uuid::from_u128(20));
        let mut tonight = Tonight::new(0, false);
        tonight.after_fight(
            bridge,
            "Bridge",
            BTreeMap::from([(mira, (5, 0)), (ash, (9, 0))]),
        );
        let mut party = Party::default();
        // Mira took a long rest on her sheet after the bridge fight.
        party.rested.insert(mira, bridge);
        let carry = party.set_tonight(Some(tonight.clone())).unwrap();
        assert_eq!(
            carry.values,
            BTreeMap::from([(ash, (9, 0))]),
            "the sheet gives Mira's HP"
        );
        // The shrine fight gives her a value, the same one by chance: it counts.
        tonight.after_fight(shrine, "Shrine", BTreeMap::from([(mira, (5, 0))]));
        let carry = party.set_tonight(Some(tonight)).unwrap();
        assert_eq!(carry.from, "several fights");
        assert_eq!(party.hp_source(mira, None), Some("Shrine"));
        assert_eq!(party.hp_source(ash, None), Some("Bridge"));
        assert_eq!(party.hp_source(Uuid::from_u128(3), Some(8)), None);
        assert_eq!(
            carry.values.get(&mira),
            Some(&(5, 0)),
            "a later fight counts again"
        );
    }
}
