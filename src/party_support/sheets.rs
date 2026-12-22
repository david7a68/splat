//! The party: its sheets, the HP that each member has now, and what the pages show of a sheet.
use crate::library::reader::SpellDisplay;
use crate::party_bar::{Glance, HpFrom, Source};
use crate::rolls::{Chip, SpellOccurrence};
use crate::state_context::StateContext;
use crate::{
    auth::Login,
    combat_sync::fraction,
    design::{self, Status, colors, icons, memo},
    party_sync::Reader,
};
use serde_json::Value;
pub use splat::character::list as array;
use splat::character::{self, EntitySnapshot};
use splat::content::dice_text::{ABILITIES, D20, DamagePart, OnSave, RollLink, plain_dice};
use splat_campaign::encounter_run::{Carry, FightRow, effect::Condition};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;
#[path = "linked.rs"]
mod linked;
pub use linked::{PendingSheet, SheetOwner, SheetStep};

/// A member's HP and temporary HP after the last fight they were in.
#[derive(Clone, PartialEq, Eq)]
struct FightHp {
    run: Uuid,
    name: String,
    values: (i64, i64),
}

/// The HP that the session's fights and long rest left.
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
        let name = name.to_owned();
        self.fights.extend(values.into_iter().map(|(id, values)| {
            let name = name.clone();
            (id, FightHp { run, name, values })
        }));
    }

    pub fn has_fights(&self) -> bool {
        !self.fights.is_empty()
    }

    /// What the next encounter starts with.
    fn carry(&self) -> Carry {
        let mut fights = self.fights.values();
        let first = fights.next();
        let from = match first {
            None => "the long rest",
            Some(first) if fights.any(|other| other.run != first.run) => "several fights",
            Some(first) => &first.name,
        };
        let values = self.fights.iter().map(|(id, fight)| (*id, fight.values));
        Carry {
            rest_order: self.rest_order,
            from: from.to_owned(),
            full: self.full,
            values: values.collect(),
            missing: self.missing.clone(),
        }
    }
}

#[derive(Default)]
pub struct Party {
    draft_editor: splat_content::recovery::Editor,
    tonight: memo::Revised<Option<Tonight>>,
    pub reader: Reader,
    linked: BTreeMap<SheetOwner, linked::Linked>,
    connected: bool,
    /// The local campaign that owns the linked sheets.
    campaign: Option<Uuid>,
    /// The campaigns whose Combat sync the DM turned off.
    pub sync_off: BTreeSet<Uuid>,
    /// The member that the DM last opened, by campaign.
    pub opened: BTreeMap<Uuid, String>,
    pub stopping: Option<crate::combat_sync::StopSync>,
    pub acts: design::Acts<Party>,
    /// Sync was on when the connection ended.
    pub sync_stopped: bool,
    /// Open the Sync tab the next time the page shows.
    pub wants_combat_sync: bool,
    pub by_hand: crate::members::ByHand,
    /// The fight whose HP a long rest on a member's sheet replaced.
    rested: BTreeMap<Uuid, Uuid>,
}

/// A member's HP, and what supplied it.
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
        let sync = self.combat_for(id);
        self.reader.errors.contains_key(id) || sync.is_some_and(|sync| sync.read_failed())
    }

    pub fn busy(&self) -> bool {
        self.reader.loading()
    }

    /// Keep every sheet current, on each frame. True after a confirmed long rest.
    pub fn sync(
        &mut self,
        ctx: &StateContext,
        campaign: Option<&splat_campaign::campaign::Campaign>,
        login: Option<&Login>,
        visible: bool,
    ) -> bool {
        let session = login.and_then(Login::session);
        self.connected = session.is_some();
        let local = campaign.map(|campaign| campaign.id);
        let opened = local.and_then(|local| self.opened.get(&local)).cloned();
        if local != self.campaign {
            self.campaign = local;
            self.linked.clear();
            self.acts.clear();
            self.stopping = None;
            self.sync_stopped = false;
            self.wants_combat_sync = false;
            let member = opened.as_ref().and_then(|id| id.parse().ok());
            if let Some(id) = member.filter(|id| self.by_hand.member(*id).is_some())
                && self.by_hand.form.is_none()
            {
                self.by_hand.select(id);
            }
        }
        let campaign =
            campaign.and_then(|c| Some((c.id, c.dndbeyond_campaign_id.clone()?, c.path.clone())));
        let wake = self.connected && campaign.is_some();
        let before = self.reader.revision.revision();
        self.reader
            .sync(ctx, login, campaign, opened.as_deref(), visible);
        if before != self.reader.revision.revision() {
            self.refresh_sheet_names();
        }
        // A sign-in that renews can still answer.
        if login.is_some() && session.is_none() {
            return false;
        }
        let rested = self.tick_combat(ctx, session, visible);
        if wake {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        rested
    }

    pub fn take_read(&mut self, record: impl Into<Arc<EntitySnapshot>>) {
        self.reader.take_read(record.into());
        self.refresh_sheet_names();
    }

    /// The sheet gives this member's HP again, until a later fight.
    pub fn long_rest_taken(&mut self, id: &str) {
        let member = self.sheet(id).map(|record| record.definition.splat_id);
        let fights = self.tonight().map(|tonight| &tonight.fights);
        if let Some(id) = member
            && let Some(fight) = fights.and_then(|fights| fights.get(&id))
        {
            let run = fight.run;
            self.rested.insert(id, run);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rested_after(&self, member: Uuid) -> Option<Uuid> {
        self.rested.get(&member).copied()
    }

    /// Publish the session's HP to the party. The next encounter starts with the answer.
    pub fn set_tonight(&mut self, mut tonight: Option<Tonight>) -> Option<Carry> {
        if let Some(session) = &mut tonight {
            let fights = &mut session.fights;
            fights.retain(|id, fight| self.rested.get(id) != Some(&fight.run));
        }
        self.tonight.set(tonight);
        self.tonight().map(Tonight::carry)
    }

    pub fn tonight(&self) -> Option<&Tonight> {
        self.tonight.as_ref()
    }

    /// What supplied a member's HP in this session, apart from the sheet.
    pub fn hp_source(&self, id: Uuid, max_hp: Option<i64>) -> Option<&str> {
        self.session_hp(id, max_hp)?.source
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn sheet(&self, id: &str) -> Option<&EntitySnapshot> {
        self.reader.sheet(id)
    }

    fn session_hp(&self, id: Uuid, max: Option<i64>) -> Option<CurrentHp<'_>> {
        let tonight = self.tonight()?;
        let (hp, temp, from, source) = match tonight.fights.get(&id) {
            Some(FightHp { values, name, .. }) => (values.0, values.1, HpFrom::Tonight, &**name),
            None if tonight.full => (max?, 0, HpFrom::LongRest, "the long rest"),
            None => return None,
        };
        Some(CurrentHp {
            hp: Some(hp),
            max,
            temp,
            from,
            source: Some(source),
        })
    }

    /// The open fight comes first, then this session, then the sheet.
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
        let (id, hp) = (record.definition.splat_id, record.initial.hp);
        let temp = record.initial.temporary_hp;
        self.current_hp(run, id, record.stat("max_hp"), Some(hp), temp)
    }

    /// The members' identities in a run: the linked members, then those made by hand.
    pub fn order(&self) -> Vec<Uuid> {
        let linked = self.reader.members.iter();
        let linked = linked.filter_map(|m| Some(self.sheet(&m.id)?.definition.splat_id));
        let by_hand = self.by_hand.members().iter().map(|member| member.id);
        linked.chain(by_hand).collect()
    }

    pub fn has_members(&self) -> bool {
        !self.reader.members.is_empty() || !self.by_hand.members().is_empty()
    }

    /// The revisions that the glances depend on, beside the run's party.
    pub fn glance_revisions(&self) -> (memo::Revision, memo::Revision, memo::Revision) {
        let sheets = self.reader.revision.revision();
        (sheets, self.tonight.revision(), self.by_hand.revision())
    }

    pub fn glances(&self, run: &BTreeMap<Uuid, FightRow>) -> Vec<Glance> {
        let hp = |glance: Glance, now: Option<CurrentHp>| {
            let fight = now.filter(|now| now.from == HpFrom::Tonight);
            Glance {
                hp: now.and_then(|now| now.hp),
                max_hp: now.and_then(|now| now.max),
                temp: now.map_or(0, |now| now.temp),
                hp_from: now.map_or(HpFrom::Sheet, |now| now.from),
                fight_name: fight.and_then(|now| now.source).map(str::to_owned),
                ..glance
            }
        };
        let in_run = |id: &Uuid| run.get(id).map(|row| row.conditions.clone());
        let linked = self.reader.members.iter().map(|member| {
            let record = self.sheet(&member.id);
            let stat = |key| record.and_then(|r| r.stat(key));
            let conditions = record.map(|r| {
                in_run(&r.definition.splat_id).unwrap_or_else(|| {
                    let names = sheet_conditions(r).into_iter();
                    names.map(Condition::Label).collect()
                })
            });
            let glance = Glance {
                id: member.id.clone(),
                name: member.name.clone(),
                portrait: record.and_then(|record| {
                    crate::party_sync::portrait_path(self.reader.local_scope()?, record)
                }),
                ac: stat("armor_class"),
                perception: stat("passive_perception"),
                insight: stat("passive_insight"),
                investigation: stat("passive_investigation"),
                spell_dc: record.and_then(spell_dc),
                conditions: conditions.unwrap_or_default(),
                ..Glance::default()
            };
            hp(glance, record.map(|record| self.sheet_hp(run, record)))
        });
        let by_hand = self.by_hand.members().iter().map(|member| {
            let facts = &member.facts;
            let glance = Glance {
                id: member.id.to_string(),
                by_hand: true,
                name: facts.name.clone(),
                portrait: member.portrait.clone(),
                ac: facts.armor_class,
                perception: facts.perception,
                insight: facts.insight,
                investigation: facts.investigation,
                conditions: in_run(&member.id).unwrap_or_default(),
                ..Glance::default()
            };
            let now = self.current_hp(run, member.id, facts.max_hp, facts.max_hp, 0);
            hp(glance, Some(now))
        });
        let mut party = linked.chain(by_hand).collect::<Vec<_>>();
        Glance::shorten_names(&mut party);
        party
    }

    /// Where the bar's HP comes from, in words. Each member's hover says its own source.
    pub fn glance_source(&self, glances: &[Glance]) -> Source {
        let source = |icon, word: &str, short| Source {
            icon,
            word: word.to_owned(),
            short,
            sheet_age: None,
            color: colors().muted,
        };
        let mut kinds: Vec<_> = glances
            .iter()
            .map(|g| {
                let hand = g.by_hand && g.hp_from == HpFrom::Sheet;
                (g.hp_from, hand, g.fight_name.as_deref())
            })
            .collect();
        kinds.sort();
        kinds.dedup();
        match kinds.as_slice() {
            [] | [(HpFrom::Sheet, false, _)] => {
                let sheets = glances.iter().filter_map(|g| self.sheet(&g.id));
                let Some(oldest) = sheets.min_by_key(|record| record.source.fetched_at) else {
                    return source(icons::WARN, "No sheets yet", "No sheets");
                };
                let fresh = freshness(oldest, self.connected);
                Source {
                    color: fresh.color,
                    sheet_age: Some(compact_age(age(oldest))),
                    ..source(
                        fresh.icon,
                        &format!("Oldest sheet read {}", record_age(oldest)),
                        "Sheets",
                    )
                }
            }
            [(HpFrom::Sheet, true, _)] => source(icons::PARTY, "From the Party page", "Party page"),
            [(HpFrom::Fight, ..)] => source(icons::RUN, "From the open fight", "This fight"),
            [(HpFrom::Fight, ..), (HpFrom::Sheet, false, _)] => source(
                icons::RUN,
                "From the open fight, else as each sheet says",
                "Fight and sheets",
            ),
            [(HpFrom::LongRest, ..)] => {
                source(icons::LONG_REST, "After the long rest", "Long rest")
            }
            [(HpFrom::Tonight, _, Some(name))] => {
                source(icons::ENCOUNTERS, &format!("After {name}"), "Last fight")
            }
            [(HpFrom::Tonight, _, Some(name)), (HpFrom::Sheet, false, _)] => source(
                icons::ENCOUNTERS,
                &format!("After {name}, else as each sheet says"),
                "Fights and sheets",
            ),
            _ => source(icons::PARTY, "HP sources vary by character", "Mixed HP"),
        }
    }

    /// The linked member that shows. A form for a member made by hand hides it.
    pub fn selected_sheet(&self) -> Option<&str> {
        let shown = self.by_hand.form.is_none() && !self.reader.members.is_empty();
        self.reader.selected.as_deref().filter(|_| shown)
    }

    /// Open a member by its id: a linked member's D&D Beyond id, or a by-hand member's.
    pub fn choose(&mut self, id: String) {
        if !self.by_hand.may_leave() {
            return;
        }
        if let Some(local) = self.campaign {
            self.opened.insert(local, id.clone());
        }
        let by_hand = id.parse::<Uuid>().ok();
        match by_hand.filter(|id| self.by_hand.member(*id).is_some()) {
            Some(id) => self.by_hand.select(id),
            None => {
                self.by_hand.selected = None;
                self.by_hand.form = None;
                self.reader.select(id);
            }
        }
    }

    /// Save the form. A member's first save also opens that member.
    pub fn save_character(&mut self) {
        self.by_hand.save();
        if let (Some(local), Some(id)) = (self.campaign, self.by_hand.selected)
            && !self.by_hand.dirty()
        {
            self.opened.insert(local, id.to_string());
        }
    }
}

/// What the run knows now, over a stored sheet's values.
pub struct LiveValues {
    pub hp: Option<i64>,
    pub max_hp: Option<i64>,
    pub temporary_hp: i64,
    pub conditions: Vec<Condition>,
    pub death_saves: character::DeathSaves,
    /// The run already drew its own block above this page.
    pub death_saves_shown: bool,
}

/// Combat sync stopped when the connection ended. It starts again when the DM connects.
pub struct SyncStopped;

impl SyncStopped {
    pub const NOTICE: &str = "Combat sync stopped when the connection to D&D Beyond ended. Changes not yet sent did not reach D&D Beyond. Connect in Settings, and sync starts again.";

    pub fn hover() -> &'static str {
        "Party sync stopped when D&D Beyond disconnected. Connect, and it starts again."
    }

    pub fn rail() -> Status<'static> {
        Status {
            icon: icons::SYNC_OFF,
            word: "Sync stopped",
            color: colors().result.warning,
        }
    }
}

/// What a sheet says a character has left.
pub struct SheetNow<'a>(&'a EntitySnapshot);

impl<'a> SheetNow<'a> {
    pub fn of(record: &'a EntitySnapshot) -> Self {
        Self(record)
    }

    fn hp(&self) -> (i64, i64) {
        let hp = self.0.initial.hp;
        (hp, self.0.stat("max_hp").unwrap_or(hp))
    }

    /// The level, the slots left and the most of each spell and pact pool.
    fn slots(&self) -> Vec<(i64, i64, i64)> {
        let pools = self.0.definition.splat_resources.iter();
        let mut slots: Vec<_> = pools
            .filter(|(_, pool)| pool.kind.as_deref() == Some("spell_slot"))
            .map(|(key, pool)| {
                let left = self.0.initial.resources.get(key).unwrap_or(&pool.max);
                (pool.level.unwrap_or(0), *left, pool.max)
            })
            .collect();
        slots.sort_unstable();
        slots
    }

    pub fn line(&self) -> String {
        let (hp, max) = self.hp();
        let mut parts = vec![format!("HP {}", fraction(hp, max))];
        match design::hp_state(Some(hp), Some(max)) {
            design::HpState::Zero => parts.push("0 HP".to_owned()),
            design::HpState::Bloodied => parts.push("Bloodied".to_owned()),
            _ => {}
        }
        let temp = self.0.initial.temporary_hp;
        parts.extend((temp > 0).then(|| format!("Temp {temp}")));
        parts.extend(self.0.stat("armor_class").map(|ac| format!("AC {ac}")));
        parts.extend(sheet_conditions(self.0));
        let slots = self.slots().into_iter();
        let slots: Vec<_> = slots
            .map(|(level, left, max)| format!("L{level} {}", fraction(left, max)))
            .collect();
        parts.extend((!slots.is_empty()).then(|| format!("Slots {}", slots.join(", "))));
        parts.join(" · ")
    }
}

/// The party together, or `None` with no sheet to go on.
pub fn party_line(sheets: &[&EntitySnapshot], connected: bool) -> Option<String> {
    let oldest = sheets.iter().min_by_key(|r| r.source.fetched_at)?;
    let sum = |values: Vec<(i64, i64)>| {
        let (left, max) = values.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        (max > 0).then(|| fraction(left, max))
    };
    let now = || sheets.iter().map(|record| SheetNow::of(record));
    let slots = now().flat_map(|sheet| sheet.slots());
    let slots = sum(slots.map(|(_, left, max)| (left, max)).collect());
    let hp = sum(now().map(|sheet| sheet.hp()).collect()).unwrap_or_default();
    let mut parts = vec![format!("Saved sheets · HP {hp}")];
    parts.extend(slots.map(|slots| format!("Slots {slots}")));
    parts.push(freshness(oldest, connected).word);
    Some(parts.join(" · "))
}

/// How old a sheet is, as a status with words.
pub struct Freshness {
    pub word: String,
    pub icon: &'static str,
    pub color: design::Color,
}

pub fn freshness(record: &EntitySnapshot, connected: bool) -> Freshness {
    let c = colors().connection;
    let (word, icon, color) = if connected {
        ("Connected", icons::ONLINE, c.connected)
    } else {
        ("Not connected", icons::OFFLINE, c.offline)
    };
    Freshness {
        word: format!("{word} · Last read {}", record_age(record)),
        icon,
        color,
    }
}

fn age(record: &EntitySnapshot) -> u64 {
    crate::hermetic::now().saturating_sub(record.source.fetched_at)
}

pub fn record_age(record: &EntitySnapshot) -> String {
    fetch_age(age(record))
}

pub fn fetch_age(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        86400..172800 => "1 day ago".into(),
        _ => format!("{} days ago", seconds / 86400),
    }
}

fn compact_age(seconds: u64) -> String {
    match seconds {
        0..60 => "now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

/// A UTC date and time.
pub fn calendar_time(seconds: u64) -> String {
    let date = splat_content_ui::roster::calendar_date(seconds);
    let (hours, minutes) = ((seconds / 3600) % 24, (seconds / 60) % 60);
    format!("{date} {hours:02}:{minutes:02}")
}

pub const SHEET_PORTRAIT: f32 = 56.0;

pub fn sheet_conditions(record: &EntitySnapshot) -> Vec<String> {
    let conditions = record.initial.conditions.iter();
    let names = conditions.filter_map(|condition| condition["name"].as_str());
    names.map(str::to_owned).collect()
}

/// The highest spell save DC on a sheet, for a caster.
pub fn spell_dc(record: &EntitySnapshot) -> Option<i64> {
    let dcs = array(&record.character.casting["saveDcs"]).iter();
    dcs.filter_map(|value| value["value"].as_i64()).max()
}

pub fn has_spells(record: &EntitySnapshot) -> bool {
    spells(&record.source.raw).next().is_some()
}

/// The sheet page with background, details, characteristics, notes and companions.
pub const BACKGROUND_PAGE: usize = 5;
/// The sheet's pages, for Party and the run's side panel.
pub const SHEET_PAGES: [(usize, &str); 6] = [
    (0, "Overview"),
    (1, "Actions"),
    (2, "Spells"),
    (3, "Equipment"),
    (4, "Features"),
    (BACKGROUND_PAGE, "Background"),
];

pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("—")
}

pub fn val(record: &EntitySnapshot, key: &str) -> String {
    crate::party_bar::known(record.stat(key))
}

pub fn signed(record: &EntitySnapshot, key: &str) -> String {
    record.stat(key).map_or_else(|| "—".into(), design::signed)
}

pub fn skill_order(record: &EntitySnapshot) -> Vec<usize> {
    let mut order: Vec<_> = (0..record.character.skills.len()).collect();
    order.sort_by_key(|&i| &record.character.skills[i].name);
    order
}

pub fn overview_death_saves(record: &EntitySnapshot, live: Option<&LiveValues>) -> Option<String> {
    let saves = match live {
        Some(live) if live.death_saves_shown => return None,
        Some(live) => &live.death_saves,
        None => &record.initial.death_saves,
    };
    let (good, bad) = (saves.successes, saves.failures);
    let successes = if good == 1 { "success" } else { "successes" };
    let failures = if bad == 1 { "failure" } else { "failures" };
    Some(format!("{good} {successes} · {bad} {failures}"))
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SheetEntry {
    pub name: String,
    pub meta: String,
    pub body: SheetBody,
    pub level: Option<u64>,
    pub preparation: Option<Preparation>,
    ritual: bool,
    /// The place of the spell's attack in [`sheet_chips`].
    pub attack: Option<usize>,
}

/// A filter's exact words come before a mention in a name or a description.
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
        let words = match search.trim() {
            "unprepared" => "Not prepared",
            "unknown" => "Preparation unknown",
            words => words,
        };
        let mut choices = Self::CHOICES.into_iter();
        choices
            .find(|(label, _)| label.eq_ignore_ascii_case(words))?
            .1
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
    /// The spell's fact that holds `search` (lowercase), as the spell prints it.
    pub fn matching_fact(&self, search: &str) -> Option<String> {
        let SheetBody::Spell(spell) = &self.body else {
            return None;
        };
        if search.is_empty() {
            return None;
        }
        let filter = SpellFilter::parse(search);
        spell.facts.iter().find_map(|(label, value)| match filter {
            Some(SpellFilter::Concentration) => {
                (label == "Concentration" && value == "Yes").then(|| label.clone())
            }
            Some(SpellFilter::Ritual) if !self.ritual || label != "Casting time" => None,
            _ => {
                let words = design::fact::words(label, [value]);
                words.to_lowercase().contains(search).then_some(words)
            }
        })
    }

    /// An open spell shows its casting facts itself. A closed cantrip needs only the fact
    /// that matched a search.
    pub fn heading(&self, open: bool, matched: Option<String>) -> Option<String> {
        let meta = (!self.meta.is_empty()).then(|| self.meta.clone());
        if !matches!(self.body, SheetBody::Spell(_)) {
            return meta;
        }
        if open {
            let preparation = self.preparation.and_then(Preparation::label);
            return preparation.map(str::to_owned);
        }
        if self.level == Some(0) || self.meta.is_empty() {
            return matched;
        }
        match matched.filter(|fact| !self.meta.contains(fact)) {
            Some(fact) => Some(format!("{} · {fact}", self.meta)),
            None => meta,
        }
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
        .unwrap_or_else(|_| character::description_text(description))
        .into()
}

/// The spell as the Library shows one, with the rules of this copy of it.
fn sheet_spell(grant: &Value, def: &Value) -> SpellDisplay {
    let mut fields = character::spell_casting(def);
    // A partial sheet has no answer for this fact.
    fields["concentration"] = def["concentration"].clone();
    if fields["casting_time"]["amount"].is_u64() && fields["casting_time"]["unit"].is_null() {
        fields["casting_time"]["unit"] = "(see description)".into();
    }
    if fields["range"]["feet"] == 0 {
        // A placeholder: the origin (Touch) or the matching attack says the distance.
        fields["range"]["feet"] = Value::Null;
    }
    let ritual_only = grant["castOnlyAsRitual"] == true;
    if ritual_only {
        fields["ritual"] = false.into();
    }
    let casting = serde_yaml_ng::to_value(fields).expect("spell fields are JSON values");
    let words = character::spell_description(def).unwrap_or(NO_DESCRIPTION);
    let mut display = SpellDisplay::from_casting(&casting, spell_markdown(words));
    let facts = &mut display.facts;
    if ritual_only {
        let time = facts.iter().position(|(key, _)| key == "Casting time");
        if let Some(at) = time {
            facts[at].0 = "Base casting time".into();
        }
        let ritual = ("Casting time".into(), "Ritual only".into());
        facts.insert(time.unwrap_or(facts.len()), ritual);
    }
    let number = |value: &Value| value.as_u64().filter(|n| *n > 0);
    let words = |value: &Value| {
        let words = value.as_str().map(str::trim).filter(|s| !s.is_empty());
        words.map(str::to_owned)
    };
    let level = number(&grant["castAtLevel"]).filter(|n| def["level"] != *n);
    let more = [
        ("Cast at level", level.map(|n| n.to_string())),
        (
            "Save DC",
            number(&grant["overrideSaveDc"]).map(|n| n.to_string()),
        ),
        ("Restriction", words(&grant["restriction"])),
        ("Printed damage", words(&def["damage"]["diceString"])),
    ];
    let more = more
        .into_iter()
        .filter_map(|(label, value)| Some((label.into(), value?)));
    facts.extend(more);
    display
}

const NO_DESCRIPTION: &str = "No description supplied.";

/// One row of a sheet page, from the sheet's own value and where it comes from.
fn sheet_entry(page: usize, v: &Value, source: &str) -> Option<SheetEntry> {
    let def = Some(&v["definition"])
        .filter(|def| def.is_object())
        .unwrap_or(v);
    let mut entry = SheetEntry {
        name: def["name"].as_str()?.into(),
        meta: String::new(),
        body: SheetBody::Prose(String::new()),
        level: def["level"].as_u64(),
        preparation: None,
        ritual: false,
        attack: None,
    };
    let mut meta = Vec::new();
    if page == 2 {
        entry.preparation = (def["level"] != 0).then(|| Preparation::of(v));
        entry.ritual = def["ritual"] == true || v["castOnlyAsRitual"] == true;
        let label = entry.preparation.and_then(Preparation::label);
        meta.extend(label.map(str::to_owned));
        let spell = sheet_spell(v, def);
        meta.extend(
            spell
                .facts
                .iter()
                .filter_map(|(label, value)| match label.as_str() {
                    "Range" | "Casting time" | "Cast at level" | "Save DC" | "Printed damage" => {
                        Some(format!("{label}: {value}"))
                    }
                    "Concentration" if value == "Yes" => Some(label.clone()),
                    _ => None,
                }),
        );
        entry.body = SheetBody::Spell(Arc::new(spell));
    } else {
        if page == 3 {
            let worn = v["equipped"] == true;
            meta.push(format!("Qty {}", v["quantity"].as_u64().unwrap_or(1)));
            meta.push(if worn { "Equipped" } else { "Carried" }.into());
            meta.extend((v["isAttuned"] == true).then(|| "Attuned".into()));
        } else {
            meta.push(
                match source {
                    "race" => "Species",
                    "class" => "Class",
                    "feat" => "Feat",
                    other => other,
                }
                .into(),
            );
        }
        let dice = def["damage"]["diceString"].as_str();
        meta.extend(dice.map(|dice| format!("Printed damage: {dice}")));
        meta.extend((def["armorClass"].as_u64()).map(|ac| format!("Armor value: {ac}")));
        let words = def["description"].as_str().or(def["snippet"].as_str());
        let words = character::description_text(words.unwrap_or(NO_DESCRIPTION));
        entry.body = SheetBody::Prose(words);
    }
    entry.meta = meta.join(" · ");
    Some(entry)
}

type Rows<'a> = Box<dyn Iterator<Item = (&'a Value, &'a str)> + 'a>;

fn rows<'a>(values: &'a Value, source: &'a str) -> Rows<'a> {
    Box::new(array(values).iter().map(move |value| (value, source)))
}

fn by_source(values: &Value) -> Rows<'_> {
    let sources = values.as_object().into_iter().flatten();
    Box::new(sources.flat_map(|(source, values)| rows(values, source)))
}

fn spells(sheet: &Value) -> impl Iterator<Item = (&Value, &str)> {
    let classes = array(&sheet["classSpells"]).iter();
    by_source(&sheet["spells"]).chain(classes.flat_map(|c| rows(&c["spells"], "Class spell")))
}

fn features(sheet: &Value) -> impl Iterator<Item = (&Value, &str)> {
    let classes = array(&sheet["classes"]).iter().flat_map(|class| {
        let level = class["level"].as_u64().unwrap_or(0);
        rows(&class["classFeatures"], text(&class["definition"]["name"]))
            .filter(move |(v, _)| v["definition"]["requiredLevel"].as_u64().unwrap_or(0) <= level)
    });
    let species = rows(&sheet["race"]["racialTraits"], "Species");
    species.chain(classes).chain(rows(&sheet["feats"], "Feat"))
}

pub fn sheet_entries(record: &EntitySnapshot, page: usize) -> Vec<SheetEntry> {
    let sheet = &record.source.raw;
    let rows: Rows<'_> = match page {
        1 => Box::new(
            by_source(&sheet["actions"]).chain(rows(&sheet["customActions"], "Custom action")),
        ),
        2 => Box::new(spells(sheet)),
        3 => Box::new(rows(&sheet["inventory"], "").chain(rows(&sheet["customItems"], ""))),
        4 => Box::new(features(sheet)),
        _ => return Vec::new(),
    };
    let entries = rows.filter_map(|(value, source)| sheet_entry(page, value, source));
    let mut entries: Vec<_> = entries.collect();
    if page == 2 {
        // Two classes can grant one spell. Remove the copies before each spell takes its
        // attack, in the sheet's order.
        let mut seen = std::collections::HashSet::new();
        entries.retain(|entry| seen.insert(entry.clone()));
        pair_attacks(record, &mut entries);
        entries.sort_by(|a, b| (a.level, &a.name).cmp(&(b.level, &b.name)));
        return entries;
    }
    if page == 4
        && let (_, Some((_, feature))) = character::profile::background(sheet)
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
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if page == 4 {
        entries.dedup();
    }
    entries
}

/// One attack as an action: its bonus with its damage, or its save DC, or its damage alone.
fn attack_chip(attack: &Value) -> Option<Chip> {
    let name = text(&attack["name"]).to_owned();
    let (value, kind) = (&attack["damage"]["value"], text(&attack["damage"]["type"]));
    let dice = value["diceString"].as_str();
    let fixed = value["fixedValue"].as_i64().filter(|n| *n != 0);
    // As the sheet prints it: `1d4+3`, or a fixed number.
    let damage = value.as_i64().map_or_else(
        || {
            let fixed = fixed.map_or_else(String::new, |n| format!("{n:+}"));
            format!("{}{fixed}", dice.unwrap_or("—"))
        },
        |n| n.to_string(),
    );
    let mut words = format!("{name} · {damage} {kind}");
    if let Some((label, distance)) = attack_reach(attack) {
        words.push_str(&format!(". {label} {distance}."));
    }
    let part = dice.map(|_| DamagePart {
        dice: plain_dice(&damage),
        kind: (!kind.is_empty()).then(|| design::reader::human_label(kind)),
        when: None,
    });
    let parts: Vec<_> = part.into_iter().collect();
    let save = &attack["saveInfo"];
    let short = text(&save["label"]).to_lowercase();
    let mut abilities = ABILITIES.into_iter();
    let ability =
        abilities.find(|name| short.len() >= 3 && name.to_lowercase().starts_with(&short));
    let link = if let Some(bonus) = attack["toHit"].as_i64() {
        RollLink::D20 {
            what: D20::Attack,
            bonus,
            label: name,
            damage: parts,
        }
    } else if let (Some(dc), Some(ability)) = (save["value"].as_i64(), ability) {
        RollLink::SaveDc {
            label: name,
            ability: ability.to_owned(),
            dc,
            success: OnSave::Unknown,
            damage: parts,
        }
    } else if !parts.is_empty() {
        RollLink::Damage { label: name, parts }
    } else {
        return None;
    };
    Chip::new(link, words)
}

/// `Reach 5 ft` or `Range 80/320 ft`, in a stat block's words.
fn attack_reach(attack: &Value) -> Option<(&'static str, String)> {
    let range = &attack["range"];
    let feet = range["value"].as_u64().filter(|feet| *feet > 0)?;
    if range["label"] == "Reach" || range["origin"] == "Melee" {
        return Some(("Reach", format!("{feet} ft")));
    }
    let long = range["longRangeValue"].as_u64().filter(|long| *long > feet);
    let long = long.map_or_else(String::new, |long| format!("/{long}"));
    Some(("Range", format!("{feet}{long} ft")))
}

/// The attacks with a roll or a save, in the sheet's order.
fn attacks(record: &EntitySnapshot) -> impl Iterator<Item = (Chip, &Value)> {
    let attacks = record.character.attacks.iter();
    attacks.filter_map(|raw| Some((attack_chip(raw)?, raw)))
}

/// Give each spell its attack. Two spells with one name take one attack each.
fn pair_attacks(record: &EntitySnapshot, entries: &mut [SheetEntry]) {
    let mut free: Vec<_> = attacks(record)
        .enumerate()
        .map(|(at, (chip, raw))| (crate::rolls::link_label(&chip.link).to_lowercase(), at, raw))
        .collect();
    for entry in entries {
        let name = entry.name.to_lowercase();
        let SheetBody::Spell(display) = &mut entry.body else {
            continue;
        };
        let Some(found) = free.iter().position(|(attack, ..)| *attack == name) else {
            continue;
        };
        let (_, at, raw) = free.remove(found);
        entry.attack = Some(at);
        let has_distance =
            (display.facts.iter()).any(|(key, _)| matches!(key.as_str(), "Range" | "Reach"));
        if let Some((label, distance)) = attack_reach(raw).filter(|_| !has_distance) {
            Arc::make_mut(display).facts.push((label.into(), distance));
        }
    }
}

/// A character's actions, from its sheet's attacks.
pub fn sheet_chips(record: &EntitySnapshot) -> Vec<Chip> {
    let chips = attacks(record).enumerate().map(|(at, (mut chip, _))| {
        chip.spell_occurrence = Some(sheet_occurrence(at));
        chip
    });
    chips.collect()
}

fn sheet_occurrence(item: usize) -> SpellOccurrence {
    SpellOccurrence {
        paragraph: 0,
        line: 0,
        item,
    }
}

/// Whether the armed action's spell needs concentration.
pub fn sheet_concentration(record: &EntitySnapshot, occurrence: SpellOccurrence) -> bool {
    sheet_entries(record, 2).iter().any(|entry| {
        entry.attack.map(sheet_occurrence) == Some(occurrence)
            && SpellFilter::Concentration.matches(entry)
    })
}

#[cfg(test)]
mod sheet_now_tests {
    use super::{EntitySnapshot, SheetNow, party_line};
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
        let mut hurt = wizard(10);
        hurt.initial.hp = 9;
        assert!(SheetNow::of(&hurt).line().starts_with("HP 9/25 · Bloodied"));
        let older = wizard(5);
        let line = party_line(&[&record, &older], false).unwrap();
        assert!(
            line.starts_with("Saved sheets · HP 34/50 · Slots 2/4 · Not connected"),
            "{line}"
        );
        assert_eq!(party_line(&[], true), None);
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
