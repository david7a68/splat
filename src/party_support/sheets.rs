//! The party: its sheets, the HP that each member has now, and what the pages show of a sheet.
use crate::library::reader::SpellDisplay;
use crate::party_bar::{Glance, HpFrom, Source, Sources, known};
use crate::rolls::{Chip, SpellOccurrence};
use crate::state_context::StateContext;
use crate::{
    auth::Login,
    combat_sync::{CombatSync, fraction},
    design::{self, Status, colors, icons, memo},
    party_sync::Reader,
};
use serde_json::Value;
pub use splat::character::list as array;
use splat::character::{self, EntitySnapshot};
use splat::content::dice_text::{ABILITIES, D20, DamagePart, OnSave, RollLink, plain_dice};
use splat_campaign::party_hp::{Sheet, Source as HpSource, Story};
use splat_combat::encounter_run::{Carry, FightRow, effect::Condition};
use splat_content::combat::Pool;
use splat_content::memo::Memo;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;
#[path = "linked.rs"]
mod linked;
#[path = "own.rs"]
mod own;
pub use linked::{Hold, PendingSheet, SheetOwner, Wait};
pub use own::{Health, Own, OwnValues};

#[derive(Default)]
pub struct Party {
    draft_editor: splat_content::recovery::Editor,
    /// What gave the party HP. Its one rule gives the HP of each member.
    story: memo::Revised<Story>,
    pub reader: Reader,
    linked: BTreeMap<SheetOwner, linked::Linked>,
    /// The first sheet that can take a rest, or none. Sync can change this between reads.
    resting: memo::Kept<(memo::Revision, usize), Option<usize>>,
    connected: bool,
    campaign: Option<Uuid>,
    pub sync_off: BTreeSet<Uuid>,
    /// The member of each campaign that the DM chose last, and the row of `current` in the list.
    current: BTreeMap<Uuid, String>,
    row: usize,
    pub stopping: Option<Vec<String>>,
    pub acts: design::Acts<Party>,
    pub sync_stopped: bool,
    pub by_hand: crate::members::ByHand,
    rested: BTreeMap<Uuid, Uuid>,
    /// The members in the open fight, which holds their HP, death saves and conditions.
    in_fight: BTreeSet<Uuid>,
    /// What the DM set on this page. `own` says which of it counts.
    pub own: OwnValues,
    editing: Option<linked::Editing>,
    /// The HP that the next fight starts with changed.
    carry_old: bool,
    places: RefCell<memo::Memo<(memo::Revision, memo::Revision), Places>>,
}

/// What the pages ask of the whole party in each frame, read when a sheet changes.
struct Places {
    of: HashMap<Uuid, (usize, String)>,
    order: Arc<[Uuid]>,
    /// The linked member whose sheet was read first.
    oldest: Option<String>,
}

// Tests: a quiet frame asks for the same count of sheets, whatever the size of the party.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static SHEETS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A member of the party: the sheet of a linked one, or the note of one made by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Member<'a> {
    Sheet(&'a str),
    ByHand(Uuid),
}

impl Member<'_> {
    pub fn is(self, id: &str) -> bool {
        match self {
            Self::Sheet(own) => own == id,
            Self::ByHand(own) => id.parse() == Ok(own),
        }
    }
}

impl std::fmt::Display for Member<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sheet(id) => f.write_str(id),
            Self::ByHand(id) => id.fmt(f),
        }
    }
}

const REST_FILLS_HP: &str = "A long rest in Splat fills only HP.";

fn sheet_numbers(record: &EntitySnapshot) -> Sheet {
    Sheet {
        max: record.stat("max_hp"),
        hp: Some(record.initial.hp),
        temp: record.initial.temporary_hp,
    }
}

pub struct CurrentHp {
    pub hp: Option<i64>,
    pub max: Option<i64>,
    pub temp: i64,
    pub from: HpFrom,
    pub temp_from: HpFrom,
}

impl Party {
    /// Why the words of this sheet can be old.
    pub fn sheet_fault(&self, id: &str) -> Option<&'static str> {
        let failed = |sync: &CombatSync| sync.enabled && sync.error.is_some();
        if self.reader.errors.contains_key(id) {
            return Some("Read failed");
        }
        self.combat_for(id)
            .is_some_and(failed)
            .then_some("Sync error")
    }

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
        let current = local.and_then(|local| self.current.get(&local)).cloned();
        if local != self.campaign {
            self.campaign = local;
            self.linked.clear();
            self.resting = None;
            self.acts.campaign(local);
            self.stopping = None;
            self.sync_stopped = false;
            self.row = 0;
            self.carry_old = true;
        }
        let campaign =
            campaign.and_then(|c| Some((c.id, c.dndbeyond_campaign_id.clone()?, c.path.clone())));
        let wake = self.connected && campaign.is_some();
        let before = self.reader.revision.revision();
        self.reader
            .sync(ctx, login, campaign, current.as_deref(), visible);
        if let Some(id) = self.by_hand.chosen.take() {
            self.write_current(id.to_string());
        }
        self.follow_members();
        if before != self.reader.revision.revision() {
            self.refresh_sheet_names();
        }
        if login.is_some() && session.is_none() {
            return false;
        }
        let rested = self.tick_combat(ctx, session, visible);
        self.show_edits();
        let rested = std::mem::take(&mut self.carry_old) || rested;
        if wake {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        rested
    }

    pub fn take_read(&mut self, record: impl Into<Arc<EntitySnapshot>>) {
        self.reader.take_read(record.into());
        self.refresh_sheet_names();
    }

    pub fn long_rest_taken(&mut self, id: &str) {
        let Some(member) = self.sheet(id).map(|record| record.definition.splat_id) else {
            return;
        };
        let fight = self.story().fight_of(member).map(|run| (member, run));
        self.rested.extend(fight);
        for value in Health::ALL {
            self.write_own(member, value, None);
        }
    }

    /// The members of this campaign are here, or nothing brings them.
    pub fn is_read(&self, campaign: Option<Uuid>) -> bool {
        let reads = self.reader.loading() && !self.reader.loaded;
        self.campaign == campaign && !(reads && self.reader.members.is_empty())
    }

    /// The answer is what each setup gives the party.
    pub fn set_story(&mut self, mut story: Story) -> Carry {
        story.rested(&self.rested);
        let before = self.story.revision();
        self.story.set(story);
        if before != self.story.revision() && !self.own.is_empty() {
            self.reader.glances_changed();
        }
        self.carry(self.story())
    }

    pub fn preview_carry(&self, mut story: Story) -> Carry {
        story.rested(&self.rested);
        self.carry(&story)
    }

    /// Tells the party who is in the open fight.
    pub fn follow_fight(&mut self, run: &BTreeMap<Uuid, FightRow>) {
        if !self.in_fight.iter().eq(run.keys()) {
            self.in_fight = run.keys().copied().collect();
        }
    }

    pub fn story(&self) -> &Story {
        &self.story
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn sheet(&self, id: &str) -> Option<&EntitySnapshot> {
        #[cfg(any(test, feature = "test-support"))]
        SHEETS_ASKED.set(SHEETS_ASKED.get() + 1);
        self.with_edits(id).or_else(|| self.reader.sheet(id))
    }

    pub fn current_hp(&self, run: &BTreeMap<Uuid, FightRow>, id: Uuid, sheet: Sheet) -> CurrentHp {
        if let Some(row) = run.get(&id) {
            return CurrentHp {
                hp: row.hp,
                max: row.max_hp.or(sheet.max),
                temp: row.temporary_hp,
                from: HpFrom::Fight,
                temp_from: HpFrom::Fight,
            };
        }
        let now = self.story().start(id, sheet, self.own_records(id));
        let source = |from| match from {
            HpSource::Sheet => HpFrom::Sheet,
            HpSource::Fight(name) => HpFrom::Tonight(name),
            HpSource::Rest => HpFrom::LongRest,
            HpSource::Page => HpFrom::Page,
        };
        CurrentHp {
            hp: splat_campaign::party_hp::fit(now.hp, sheet.max, false),
            max: sheet.max,
            temp: now.temp,
            from: source(now.from),
            temp_from: source(now.temp_from),
        }
    }

    pub fn sheet_hp(&self, run: &BTreeMap<Uuid, FightRow>, record: &EntitySnapshot) -> CurrentHp {
        self.current_hp(run, record.definition.splat_id, sheet_numbers(record))
    }

    /// The member's numbers in one line, with the HP that `next_fight` adds up.
    pub fn sheet_line(&self, record: &EntitySnapshot, changed_ac: bool) -> String {
        let now = self.sheet_hp(&BTreeMap::new(), record);
        let hp = now.hp.unwrap_or(record.initial.hp);
        let max = now.max.unwrap_or(hp);
        let mut parts = vec![format!("HP {}", fraction(hp, max))];
        parts.extend(design::hp_word(Some(hp), Some(max)).map(|(_, word, _)| word.to_owned()));
        parts.extend((now.temp > 0).then(|| format!("Temp {}", now.temp)));
        let label = if changed_ac { "Sheet AC" } else { "AC" };
        parts.extend(record.stat("armor_class").map(|ac| format!("{label} {ac}")));
        parts.extend(sheet_conditions(record));
        let slots = sheet_slots(record).into_iter();
        let slots: Vec<_> = slots
            .map(|(level, left, max)| format!("L{level} {}", fraction(left, max)))
            .collect();
        parts.extend((!slots.is_empty()).then(|| format!("Slots {}", slots.join(", "))));
        parts.join(" · ")
    }

    /// What the next fight starts with: the HP of tonight, or of the sheets.
    pub fn next_fight(&self, sheets: &[&EntitySnapshot]) -> Option<String> {
        let none = BTreeMap::new();
        let now = sheets.iter().map(|record| self.sheet_hp(&none, record));
        party_line(sheets, &now.collect::<Vec<_>>(), self.connected)
    }

    /// The sheet does not know the long rest that `sheet_hp` counts.
    pub fn rest_note(
        &self,
        run: &BTreeMap<Uuid, FightRow>,
        record: &EntitySnapshot,
    ) -> Option<String> {
        let (now, sheet) = (self.sheet_hp(run, record), &record.initial);
        let apart = now.hp != Some(sheet.hp);
        let used = |(key, pool): (&String, &Pool)| {
            let left = sheet.resources.get(key);
            left.is_some_and(|left| *left < pool.max)
        };
        let used = record.definition.splat_resources.iter().any(used)
            || sheet.hit_dice_spent.values().any(|spent| *spent > 0);
        let hp = || format!(", which says {} HP", fraction(sheet.hp, known(now.max)));
        let hp = apart.then(hp).unwrap_or_default();
        let words = format!("From the sheet{hp}. {REST_FILLS_HP}");
        (now.from == HpFrom::LongRest && (apart || used)).then_some(words)
    }

    /// The death saves that go with `sheet_hp`. A fight that ended and a rest leave none.
    pub fn death_saves(
        &self,
        run: &BTreeMap<Uuid, FightRow>,
        record: &EntitySnapshot,
    ) -> Option<String> {
        let now = self.sheet_hp(run, record);
        let sheet = &record.initial.death_saves;
        let saves = match now.from {
            HpFrom::Fight => run.get(&record.definition.splat_id)?.death_saves,
            HpFrom::Sheet => (sheet.successes, sheet.failures),
            HpFrom::Page | HpFrom::Maximum => return None,
            _ if self
                .own(record.definition.splat_id, Health::Death)
                .is_some() =>
            {
                (sheet.successes, sheet.failures)
            }
            HpFrom::Tonight(_) | HpFrom::LongRest => return None,
        };
        overview_death_saves(now.hp, saves)
    }

    /// The notes of the members.
    pub fn order(&self) -> Arc<[Uuid]> {
        self.places(|places| places.order.clone())
    }

    /// The member whose note this is: its place in [`Party::glances`], and its id.
    pub fn member_of(&self, note: Uuid) -> Option<(usize, String)> {
        self.places(|places| places.of.get(&note).cloned())
    }

    /// Each accepted sheet has a new revision, also when only its age changes.
    fn places<T>(&self, ask: impl FnOnce(&Places) -> T) -> T {
        let mut places = self.places.borrow_mut();
        ask(places.get_or(self.numbers(), || self.read_places()))
    }

    fn read_places(&self) -> Places {
        let mut oldest = None;
        let linked = self.reader.members.iter().map(|member| {
            let sheet = self.sheet(&member.id);
            if let Some(sheet) = sheet {
                let read = (sheet.source.fetched_at, &member.id);
                oldest = Some(oldest.map_or(read, |first| read.min(first)));
            }
            (sheet.map(|r| r.definition.splat_id), member.id.clone())
        });
        let by_hand = self.by_hand.members().iter();
        let by_hand = by_hand.map(|member| (Some(member.id), member.id.to_string()));
        let (mut of, mut order) = (HashMap::new(), Vec::new());
        for (at, (note, id)) in linked.chain(by_hand).enumerate() {
            if let Some(note) = note {
                order.push(note);
                of.entry(note).or_insert((at, id));
            }
        }
        Places {
            of,
            order: order.into(),
            oldest: oldest.map(|(_, id)| id.clone()),
        }
    }

    /// The character made by hand at this place of the party.
    pub fn made_by_hand(&self, at: usize) -> Option<&crate::members::Member> {
        let at = at.checked_sub(self.reader.members.len())?;
        self.by_hand.members().get(at)
    }

    pub fn has_members(&self) -> bool {
        self.member_count() > 0
    }

    pub fn member_count(&self) -> usize {
        self.reader.members.len() + self.by_hand.members().len()
    }

    /// The sheets with what the DM set, and the members made by hand.
    pub fn numbers(&self) -> (memo::Revision, memo::Revision) {
        (self.reader.revision.revision(), self.by_hand.revision())
    }

    pub fn glance_revisions(&self) -> (memo::Revision, memo::Revision, memo::Revision) {
        let sheets = self.reader.revision.revision();
        (sheets, self.story.revision(), self.by_hand.revision())
    }

    pub fn glances(&self, run: &BTreeMap<Uuid, FightRow>) -> Vec<Glance> {
        let current = |glance: Glance, now: CurrentHp| Glance {
            ac: glance
                .note
                .and_then(|id| run.get(&id))
                .map_or(glance.ac, |row| row.armor_class),
            hp: now.hp,
            max_hp: now.max,
            temp: now.temp,
            hp_from: now.from,
            temp_from: now.temp_from,
            ..glance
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
                note: record.map(|record| record.definition.splat_id),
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
            match record {
                Some(record) => current(glance, self.sheet_hp(run, record)),
                None => glance,
            }
        });
        let by_hand = self.by_hand.members().iter().map(|member| {
            let facts = &member.facts;
            let glance = Glance {
                id: member.id.to_string(),
                note: Some(member.id),
                by_hand: true,
                name: facts.name.clone(),
                portrait: member.portrait.clone(),
                ac: facts.armor_class,
                perception: facts.perception,
                insight: facts.insight,
                investigation: facts.investigation,
                conditions: in_run(&member.id).unwrap_or_else(|| {
                    let names = facts.conditions.iter().cloned();
                    names.map(Condition::Label).collect()
                }),
                ..Glance::default()
            };
            current(glance, self.by_hand_hp(run, member))
        });
        let mut party = linked.chain(by_hand).collect::<Vec<_>>();
        Glance::shorten_names(&mut party);
        Glance::mark_sources(&mut party);
        party
    }

    /// Where most members' HP comes from, and who differs.
    pub fn glance_source(&self, sources: &Sources) -> Source {
        const MIXED: &str = "Mixed HP";
        let plain = |icon, word: String, short| Source {
            icon,
            word,
            short,
            sheet_age: None,
            color: colors().muted,
        };
        let oldest = self.places(|places| places.oldest.clone());
        let oldest = oldest.and_then(|id| self.sheet(&id));
        let source = match (&sources.common, oldest) {
            (HpFrom::Fight, _) => plain(icons::RUN, "From the open fight".into(), "This fight"),
            (HpFrom::LongRest, _) => {
                plain(icons::LONG_REST, "After the long rest".into(), "Long rest")
            }
            (HpFrom::Tonight(name), _) => {
                plain(icons::ENCOUNTERS, format!("After {name}"), "Last fight")
            }
            (HpFrom::Sheet, Some(oldest)) => {
                let (fresh, age) = (connection(self.connected), record_age(oldest));
                Source {
                    icon: fresh.icon,
                    word: format!("Oldest sheet read {age}"),
                    short: "Sheets",
                    sheet_age: Some(age),
                    color: fresh.color,
                }
            }
            (HpFrom::Maximum, _) => plain(icons::PARTY, "At maximum HP".into(), "Max HP"),
            (HpFrom::Page, _) => plain(icons::PARTY, "From the Party page".into(), "Party page"),
            _ if sources.by_hand => plain(icons::PARTY, "From the Party page".into(), "Party page"),
            _ => plain(icons::WARN, "No sheets yet".into(), "No sheets"),
        };
        match sources.apart.as_slice() {
            [] => source,
            [one] => {
                let word = format!("{}, except {one}", source.word);
                plain(source.icon, word, MIXED)
            }
            _ => plain(icons::PARTY, "HP sources vary by character".into(), MIXED),
        }
    }

    /// The members in the order of the list.
    fn everyone(&self) -> impl Iterator<Item = Member<'_>> {
        let sheets = self.reader.members.iter();
        let by_hand = self.by_hand.members().iter();
        let sheets = sheets.map(|member| Member::Sheet(&member.id));
        sheets.chain(by_hand.map(|member| Member::ByHand(member.id)))
    }

    /// The member that is open, or was open last. The marks, the pickers, the keys and a page that
    /// opens a member by itself all start here. One that has gone leaves its place to the
    /// neighbour. The form of a new character shows no member.
    pub fn current(&self) -> Option<Member<'_>> {
        if let Some(form) = &self.by_hand.form {
            return form.id().map(Member::ByHand);
        }
        let id = self.current.get(&self.campaign?);
        let kept = id.and_then(|id| self.everyone().find(|member| member.is(id)));
        kept.or_else(|| {
            let neighbour = self.everyone().nth(self.row);
            let neighbour = neighbour.or_else(|| self.everyone().last());
            // The sheets can still come before the members made by hand.
            let reads = self.reader.loading() && !self.reader.loaded;
            neighbour.filter(|member| !reads || matches!(member, Member::Sheet(_)))
        })
    }

    /// The DM chose this member, by a press or by the save of a character.
    fn write_current(&mut self, id: String) {
        if let Some(local) = self.campaign {
            self.current.insert(local, id);
        }
    }

    /// Follows the members as they come and go. When the roster says that the chosen one left, the
    /// neighbour takes their place. The cache can lack a member, so it writes nothing.
    fn follow_members(&mut self) {
        let Some(local) = self.campaign else {
            return;
        };
        let chosen = self.current.get(&local);
        let here = chosen.is_some_and(|id| self.everyone().any(|member| member.is(id)));
        // A form that the page opened by itself gives its place to the chosen member.
        let form = self.by_hand.form.as_ref().filter(|form| !form.dirty());
        let form = form.and_then(|form| form.id());
        if here && form.is_some_and(|id| chosen != Some(&id.to_string())) {
            self.by_hand.form = None;
        }
        let Some(now) = self.current() else {
            return;
        };
        let row = self.everyone().position(|member| member == now);
        let (id, sheet) = (now.to_string(), matches!(now, Member::Sheet(_)));
        self.row = row.unwrap_or(self.row);
        if sheet {
            self.reader.keep_fresh(id.clone());
        }
        if !here && self.reader.has_roster() {
            self.write_current(id);
        }
    }

    /// The current member of each campaign, for the next start.
    pub fn current_members(&self) -> &BTreeMap<Uuid, String> {
        &self.current
    }

    pub fn restore_current(&mut self, members: BTreeMap<Uuid, String>) {
        self.current = members;
    }

    pub fn selected_sheet(&self) -> Option<&str> {
        match self.current()? {
            Member::Sheet(id) => Some(id),
            Member::ByHand(_) => None,
        }
    }

    /// False when a form with unsaved values keeps another member, or a new one.
    pub fn choose(&mut self, id: String) -> bool {
        let hand = id.parse().ok();
        if !hand.is_some_and(|id| self.by_hand.dirty_for(id)) {
            if !self.by_hand.leave() {
                return false;
            }
            match hand.filter(|id| self.by_hand.member(*id).is_some()) {
                Some(member) => self.by_hand.open(member),
                None => self.reader.keep_fresh(id.clone()),
            }
        }
        self.write_current(id);
        true
    }
}

/// The Hit Dice that are left, of the character's level.
pub fn hit_dice(record: &EntitySnapshot) -> Option<(i64, i64)> {
    let (level, spent) = (record.character.level, &record.initial.hit_dice_spent);
    let left = spent
        .values()
        .fold(level, |left, used| left.saturating_sub(*used));
    let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    (level > 0 && !spent.is_empty()).then(|| (count(left), count(level)))
}

pub fn sheet_slots(record: &EntitySnapshot) -> Vec<(i64, i64, i64)> {
    let pools = record.definition.splat_resources.iter();
    let pools = pools.filter(|(_, pool)| pool.kind.as_deref() == Some("spell_slot"));
    let slots = pools.map(|(key, pool)| {
        let left = record.initial.resources.get(key).unwrap_or(&pool.max);
        (pool.level.unwrap_or(0), *left, pool.max)
    });
    let mut slots: Vec<_> = slots.collect();
    slots.sort_unstable();
    slots
}

fn party_line(sheets: &[&EntitySnapshot], now: &[CurrentHp], connected: bool) -> Option<String> {
    let oldest = sheets.iter().min_by_key(|r| r.source.fetched_at)?;
    let sum = |values: Vec<(i64, i64)>| {
        let (left, max) = values.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        (max > 0).then(|| fraction(left, max))
    };
    let slots = sheets.iter().flat_map(|record| sheet_slots(record));
    let slots = sum(slots.map(|(_, left, max)| (left, max)).collect());
    let hp = now.iter().map(|now| {
        let hp = now.hp.unwrap_or_default();
        (hp, now.max.unwrap_or(hp))
    });
    let hp = sum(hp.collect()).unwrap_or_default();
    let one = now.iter().all(|one| one.from == now[0].from);
    let from = now[0].from.phrase().filter(|_| one);
    let mut parts = vec![match from {
        Some(from) => format!("Party · HP {hp} {from}"),
        None if one => format!("Saved sheets · HP {hp}"),
        None => format!("Party · HP {hp}"),
    }];
    let old = match now[0].from {
        HpFrom::LongRest => " before the rest",
        _ => "",
    };
    parts.extend(slots.map(|slots| format!("Slots {slots}{old}")));
    parts.push(connection(connected).word.to_owned());
    parts.push(format!("Last read {}", record_age(oldest)));
    Some(parts.join(" · "))
}

pub fn connection(connected: bool) -> Status<'static> {
    let c = colors().connection;
    let (word, icon, color) = if connected {
        ("Connected", icons::ONLINE, c.connected)
    } else {
        ("Not connected", icons::OFFLINE, c.offline)
    };
    Status { icon, word, color }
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

pub fn calendar_time(seconds: u64) -> String {
    let date = splat_content_ui::roster::calendar_date(seconds);
    let (hours, minutes) = ((seconds / 3600) % 24, (seconds / 60) % 60);
    format!("{date} {hours:02}:{minutes:02}")
}

pub const SHEET_PORTRAIT: f32 = 56.0;

pub fn sheet_conditions(record: &EntitySnapshot) -> Vec<String> {
    let conditions = record.initial.conditions.iter();
    let names = conditions.filter_map(|condition| {
        let name = condition["name"].as_str()?;
        let level = condition["level"].as_u64();
        Some(splat_content::combat::condition_label(name, level))
    });
    names.collect()
}

pub fn spell_dc(record: &EntitySnapshot) -> Option<i64> {
    let dcs = array(&record.character.casting["saveDcs"]).iter();
    dcs.filter_map(|value| value["value"].as_i64()).max()
}

pub fn has_spells(record: &EntitySnapshot) -> bool {
    spells(&record.source.raw).next().is_some()
}

/// A class gives this character a spell that takes a slot.
pub fn casts_from_slots(record: &EntitySnapshot) -> bool {
    let mut spells = spells(&record.source.raw);
    spells.any(|(spell, source)| {
        let level = spell["definition"]["level"].as_u64();
        level > Some(0) && matches!(source, "class" | CLASS_SPELL)
    })
}

pub const BACKGROUND_PAGE: usize = 5;
pub const SHEET_PAGES: [(usize, &str); 6] = [
    (0, "Stat block"),
    (1, "Actions"),
    (2, "Spells"),
    (3, "Equipment"),
    (4, "Traits"),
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

/// The death saves at 0 HP, or while one is marked.
pub fn overview_death_saves(hp: Option<i64>, (good, bad): (u64, u64)) -> Option<String> {
    let shows = hp == Some(0) || good + bad > 0;
    shows.then(|| format!("Successes {good} · Failures {bad}"))
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SheetEntry {
    pub name: String,
    pub meta: String,
    pub body: SheetBody,
    pub level: Option<u64>,
    prepared: bool,
    pub attack: Option<usize>,
    /// The item of the character's inventory that this is.
    pub item: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpellFilter {
    Prepared,
    Always,
    Unprepared,
    Unknown,
    Ritual,
    Concentration,
}

impl SpellFilter {
    pub const ALL: [Self; 6] = [
        Self::Prepared,
        Self::Always,
        Self::Unprepared,
        Self::Unknown,
        Self::Ritual,
        Self::Concentration,
    ];

    pub fn words(self) -> &'static str {
        match self {
            Self::Prepared => "Prepared",
            Self::Always => "Always prepared",
            Self::Unprepared => "Not prepared",
            Self::Unknown => "Preparation unknown",
            Self::Ritual => "Ritual",
            Self::Concentration => "Concentration",
        }
    }

    pub fn matches(self, entry: &SheetEntry) -> bool {
        let SheetBody::Spell(spell) = &entry.body else {
            return false;
        };
        let has = |name: &str, word: &str| {
            let mut facts = spell.facts.iter();
            facts.any(|(label, value)| label == name && value.contains(word))
        };
        match self {
            Self::Prepared => entry.prepared,
            Self::Always | Self::Unprepared | Self::Unknown => entry.meta == self.words(),
            Self::Ritual => has("Casting time", "Ritual"),
            Self::Concentration => has("Concentration", "Yes"),
        }
    }
}

impl SheetEntry {
    fn new(name: String, meta: String, words: String) -> Self {
        Self {
            name,
            meta,
            body: SheetBody::Prose(words),
            level: None,
            prepared: false,
            attack: None,
            item: None,
        }
    }

    pub fn matching_fact(&self, search: &str) -> Option<String> {
        let SheetBody::Spell(spell) = &self.body else {
            return None;
        };
        let facts = spell.facts.iter().filter(|_| !search.is_empty());
        let mut facts = facts.map(|(label, value)| design::fact::words(label, [value]));
        facts.find(|words| plain_words(words).contains(search))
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

fn sheet_spell(grant: &Value, def: &Value) -> SpellDisplay {
    let mut fields = character::spell_casting(def);
    fields["concentration"] = def["concentration"].clone();
    if fields["casting_time"]["amount"].is_u64() && fields["casting_time"]["unit"].is_null() {
        fields["casting_time"]["unit"] = "(see description)".into();
    }
    if fields["range"]["feet"] == 0 {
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
    if let Some((_, time)) = facts.iter_mut().find(|(key, _)| key == "Casting time")
        && ritual_only
    {
        *time = format!("Ritual only ({time})");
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

fn printed_words(def: &Value) -> Option<String> {
    // Find reads the closed folds of a sheet in each frame.
    static WORDS: Memo<String> = Memo::new(128);
    let words = def["description"].as_str().or(def["snippet"].as_str())?;
    Some(WORDS.get_or(&[words.as_bytes()], || {
        #[cfg(any(test, feature = "test-support"))]
        splat::content::work::entry_work(splat::content::work::EntryWork::Text);
        character::description_text(words)
    }))
}

pub fn definition_words(def: &Value) -> String {
    printed_words(def).unwrap_or_else(|| NO_DESCRIPTION.to_owned())
}

fn sheet_entry(page: usize, v: &Value, source: &str) -> Option<SheetEntry> {
    let def = Some(&v["definition"])
        .filter(|def| def.is_object())
        .unwrap_or(v);
    let name = def["name"].as_str()?.to_owned();
    let mut entry = SheetEntry::new(name, String::new(), String::new());
    entry.level = def["level"].as_u64();
    let mut meta = Vec::new();
    if page == 2 {
        // A spell that is simply prepared needs no words.
        let (prepared, words) = match v["prepared"].as_bool() {
            _ if def["level"] == 0 => (false, None),
            _ if v["alwaysPrepared"] == true => (true, Some(SpellFilter::Always)),
            Some(true) => (true, None),
            Some(false) => (false, Some(SpellFilter::Unprepared)),
            None => (false, Some(SpellFilter::Unknown)),
        };
        entry.prepared = prepared;
        meta.extend(words.map(|state| state.words().to_owned()));
        entry.body = SheetBody::Spell(Arc::new(sheet_spell(v, def)));
    } else {
        if page == 3 {
            entry.item = v["definition"]
                .is_object()
                .then(|| v["id"].as_u64())
                .flatten();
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
        entry.body = SheetBody::Prose(match page {
            3 => definition_words(def),
            _ => printed_words(def).unwrap_or_default(),
        });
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

const CLASS_SPELL: &str = "Class spell";

fn spells(sheet: &Value) -> impl Iterator<Item = (&Value, &str)> {
    let classes = array(&sheet["classSpells"]).iter();
    by_source(&sheet["spells"]).chain(classes.flat_map(|c| rows(&c["spells"], CLASS_SPELL)))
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

/// The words of a text, to compare and to find: lower case, one space between them, and no
/// punctuation or bracket around one. A number, its sign and dice stay whole.
pub fn plain_words(text: &str) -> String {
    let around = |c| ".,;:!?()[]{}".contains(c);
    let words = text
        .split_whitespace()
        .map(|word| word.trim_matches(around));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").to_lowercase()
}

/// The actions for the page that has the traits too. A trait of the same name can say all the words
/// of an action, as one run of whole words. An action with a fact after its source stays.
fn unsaid_actions(record: &EntitySnapshot) -> Vec<SheetEntry> {
    let (mut actions, traits) = (sheet_entries(record, 1), sheet_entries(record, 4));
    actions.retain(|action| {
        let whole = |entry: &SheetEntry| format!(" {} ", plain_words(entry.body.words()));
        let words = whole(action);
        let mut same = traits.iter().filter(|a| a.name == action.name);
        let said = same.any(|a| words.trim().is_empty() || whole(a).contains(&words));
        !said || action.meta.contains(" · ")
    });
    actions
}

pub fn sheet_entries(record: &EntitySnapshot, page: usize) -> Vec<SheetEntry> {
    let sheet = &record.source.raw;
    let rows: Rows<'_> = match page {
        0 => return unsaid_actions(record),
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
        let words = feature.description;
        entries.push(SheetEntry::new(feature.name, "Background".into(), words));
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if page == 4 {
        entries.dedup();
    }
    entries
}

fn attack_chip(attack: &Value) -> Option<Chip> {
    let name = text(&attack["name"]).to_owned();
    let (value, kind) = (&attack["damage"]["value"], text(&attack["damage"]["type"]));
    let dice = value["diceString"].as_str();
    let fixed = value["fixedValue"].as_i64().filter(|n| *n != 0);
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

pub fn sheet_chips(record: &EntitySnapshot) -> Vec<Chip> {
    let chips = attacks(record).enumerate().map(|(at, (mut chip, _))| {
        chip.occurrence = Some(crate::rolls::Occurrence::Spell(sheet_occurrence(at)));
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

pub fn sheet_concentration(record: &EntitySnapshot, occurrence: SpellOccurrence) -> bool {
    sheet_entries(record, 2).iter().any(|entry| {
        entry.attack.map(sheet_occurrence) == Some(occurrence)
            && SpellFilter::Concentration.matches(entry)
    })
}

#[cfg(test)]
mod sheet_now_tests {
    use super::EntitySnapshot;
    use serde_json::json;
    use splat_campaign::party_hp::fixture::{Told, told};

    #[test]
    fn death_saves_show_at_zero_or_while_one_is_marked() {
        let words = |hp, saves| super::overview_death_saves(hp, saves);
        assert_eq!(words(Some(1), (0, 0)), None);
        let none_marked = words(Some(0), (0, 0));
        assert_eq!(none_marked.as_deref(), Some("Successes 0 · Failures 0"));
        let marked = words(Some(1), (1, 2));
        assert_eq!(marked.as_deref(), Some("Successes 1 · Failures 2"));
    }

    #[test]
    fn an_action_is_left_out_when_the_trait_of_its_name_says_its_words() {
        for (action, words, said) in [
            (
                "Gain Expertise in one skill",
                "Gain Expertise in one skill.",
                true,
            ),
            (
                "Deal 2d6 + 3 fire damage.",
                "Deal 2d6 + 3<br>fire damage.",
                true,
            ),
            (
                "(Once per rest) regain HP!",
                "Once per rest, regain HP: 5.",
                true,
            ),
            ("", "Move up to 15 feet.", true),
            ("5 feet.", "Move up to 15 feet.", false),
            ("Move 5 miles", "Move 1.5 miles", false),
            ("Gain +3 AC", "Gain 3 AC", false),
            ("Deal 2d6", "Deal 2d6+3 damage", false),
            ("Gain one skill", "Gain Expertise in one skill.", false),
        ] {
            let mut record = wizard(0);
            let entry = |words| json!([{"name": "Same", "description": words}]);
            record.source.raw["customActions"] = entry(action);
            record.source.raw["feats"] = entry(words);
            let left = super::sheet_entries(&record, 0);
            assert_eq!(left.is_empty(), said, "{action:?} beside {words:?}");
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
        let computed = json!({"characterId": 123, "name": "Example", "campaign": {"id": 456}, "level": 1, "armorClass": 19, "proficiencyBonus": 2, "initiativeBonus": 7, "passivePerception": 15, "passiveInsight": 12, "passiveInvestigation": 13, "abilities": abilities, "skills": skills, "hitPointInfo": {"maximum": 25, "current": 17, "temp": 4}, "deathSaveInfo": {"successCount": 0, "failCount": 0}, "speeds": [{"name": "Walking", "distance": 40}], "race": {"name": "Goblin"}, "classes": [], "attacks": [], "castingInfo": {"saveDcs": []}, "conditions": [{"name": "Poisoned"}], "inspiration": false});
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
        assert_eq!(entries[0].meta, "Not prepared");
        assert_eq!(entries[1].meta, "");
        let states = &super::SpellFilter::ALL[..4];
        let kept = |entry| states.iter().map(move |state| state.matches(entry));
        let kept = entries.iter().map(|entry| kept(entry).collect::<Vec<_>>());
        let wanted = [[false, false, true, false], [true, false, false, false]];
        assert_eq!(kept.collect::<Vec<_>>(), wanted);
        for entry in &entries {
            assert!(super::SpellFilter::Ritual.matches(entry));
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
            "Casting time: Ritual only (1 action)",
            "Cast at level: 3",
            "Save DC: 15",
            "Restriction: While holding the staff",
        ] {
            assert_eq!(
                copies[1]
                    .matching_fact(&super::plain_words(fact))
                    .as_deref(),
                Some(fact)
            );
        }
    }

    #[test]
    fn a_long_rest_in_splat_says_what_the_sheet_still_holds() {
        let no_fight = std::collections::BTreeMap::new();
        let mut party = super::Party::default();
        let mut note = |full: bool, hp, slots: i64, dice| {
            let rest = full.then(|| Told::rest(20, 1));
            party.set_story(told(rest.as_slice(), true));
            let mut record = wizard(10);
            record.initial.hp = hp;
            record.initial.hit_dice_spent.insert("8".into(), dice);
            for left in record.initial.resources.values_mut() {
                *left = slots;
            }
            party.rest_note(&no_fight, &record)
        };
        let whole = "A long rest in Splat fills only HP.";
        let hurt = format!("From the sheet, which says 17/25 HP. {whole}");
        assert_eq!(note(true, 17, 1, 0), Some(hurt.clone()));
        assert_eq!(note(true, 17, 2, 0), Some(hurt));
        let used = format!("From the sheet. {whole}");
        assert_eq!(note(true, 25, 1, 0), Some(used.clone()));
        assert_eq!(note(true, 25, 2, 1), Some(used), "only a Hit Die");
        assert_eq!(note(true, 25, 2, 0), None, "the sheet took the rest too");
        assert_eq!(note(false, 17, 1, 1), None, "no rest, or its Undo");
    }

    #[test]
    fn a_sheet_says_what_is_left_and_the_party_line_adds_it_up() {
        let record = wizard(10);
        let mut party = super::Party::default();
        assert_eq!(
            party.sheet_line(&record, false),
            "HP 17/25 · Temp 4 · AC 19 · Poisoned · Slots L1 1/2"
        );
        let mut hurt = wizard(10);
        hurt.initial.hp = 9;
        let line = party.sheet_line(&hurt, false);
        assert!(line.starts_with("HP 9/25 · Bloodied"));
        let older = wizard(5);
        let sheets = [&record, &older];
        for (rest, starts) in [
            (false, "Saved sheets · HP 34/50 · Slots 2/4 · Not connected"),
            (
                true,
                "Party · HP 50/50 after the long rest · Slots 2/4 before the rest · Not connected",
            ),
        ] {
            let rest = rest.then(|| Told::rest(20, 1));
            party.set_story(told(rest.as_slice(), true));
            let line = party.next_fight(&sheets).unwrap();
            assert!(line.starts_with(starts), "{line}");
            // Each row has the HP that the line adds up.
            let row = if rest.is_some() {
                "HP 25/25 · AC 19"
            } else {
                "HP 17/25 · Temp 4"
            };
            assert!(party.sheet_line(&record, false).starts_with(row));
        }
        assert_eq!(party.next_fight(&[]), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use splat_campaign::party_hp::{
        Mark,
        fixture::{Told, told},
    };

    const WHOLE: Sheet = Sheet {
        max: Some(30),
        hp: Some(30),
        temp: 0,
    };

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
        for none in [Value::Null, json!({"origin": "Touch", "value": 0})] {
            let text = words(none);
            assert!(!text.contains("Reach") && !text.contains("Range"), "{text}");
            assert!(text.starts_with("Dagger · "), "{text}");
        }
    }

    #[test]
    fn a_fights_higher_maximum_does_not_raise_the_sheet_limit() {
        let id = Uuid::from_u128(1);
        let fight = Told::fight(10, 1, "Bridge", &[(id, (33, 2))]);
        let mut party = Party::default();
        party.set_story(told(&[fight], true));
        let now = party.current_hp(&BTreeMap::new(), id, WHOLE);
        assert_eq!((now.hp, now.max, now.temp), (Some(30), Some(30), 2));
        assert_eq!(now.from.words(), Some("Bridge"));
        let carry = party.story().carry(std::iter::once((id, WHOLE, [None; 2])));
        for (max, hp) in [(30, 30), (35, 33)] {
            assert_eq!(carry.hp(id, Some(max)).unwrap().0, [Some(hp), Some(2)]);
        }
    }

    /// A long rest one sheet took from the DM screen replaces that member's value from
    /// tonight's fights, and only that member's: the fight that gave it is the one the rest
    /// replaced. A later fight that gives the member a value counts again, whatever the value.
    #[test]
    fn a_rest_on_one_sheet_replaces_its_fight_value_until_a_later_fight() {
        let (mira, ash) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let after = [(mira, (5, 0)), (ash, (9, 0))];
        let mut tonight = vec![Told::fight(10, 1, "Bridge", &after)];
        let mut party = Party::default();
        party.set_story(told(&tonight, true));
        let mut mark = Mark::new([None; 2], WHOLE.max, [true; 2]);
        let mut in_setup = |party: &Party, sheet: Sheet, now| {
            let carry = party
                .story()
                .carry(std::iter::once((mira, sheet, [None; 2])));
            let given = carry.follow(mira, sheet.max, [Some(now), Some(0)], &mut mark);
            given.unwrap().shown[0]
        };
        assert_eq!(in_setup(&party, WHOLE, 5), Some(5));
        assert_eq!(in_setup(&party, WHOLE, 20), Some(20), "the DM's number");
        // Mira took a long rest on her sheet after the bridge fight.
        party.rested.insert(mira, Uuid::from_u128(10));
        party.set_story(told(&tonight, true));
        assert_eq!(in_setup(&party, WHOLE, 20), Some(30), "the rest is newer");
        assert_eq!(in_setup(&party, WHOLE, 20), Some(20));
        let (max, hp) = (Some(35), Some(35));
        let level = Sheet { max, hp, temp: 0 };
        assert_eq!(in_setup(&party, level, 20), Some(20), "a new maximum");
        let from = |party: &Party, id, max| {
            let (hp, temp) = (None, 0);
            let now = party.current_hp(&BTreeMap::new(), id, Sheet { max, hp, temp });
            now.from
        };
        assert_eq!(from(&party, mira, None), HpFrom::Sheet);
        assert_eq!(from(&party, ash, None).words(), Some("Bridge"));
        // The shrine fight gives her a value, the same one by chance: it counts.
        tonight.push(Told::fight(20, 2, "Shrine", &after[..1]));
        party.set_story(told(&tonight, true));
        let players = [mira, ash].into_iter().map(|id| (id, WHOLE, [None; 2]));
        let carry = party.story().carry(players);
        assert_eq!(carry.sources(mira), Some(["Shrine"; 2]));
        assert_eq!(carry.sources(ash), Some(["Bridge"; 2]));
        assert_eq!(from(&party, mira, None).words(), Some("Shrine"));
        assert_eq!(from(&party, ash, None).words(), Some("Bridge"));
        assert_eq!(from(&party, Uuid::from_u128(3), Some(8)).words(), None);
    }

    /// The HP that the DM set counts while nothing newer gave the member HP in that campaign. It is
    /// a question of the newest event, so an Undo of the event brings the HP back.
    #[test]
    fn the_hp_that_the_dm_set_counts_until_something_newer() {
        let mira = Uuid::from_u128(1);
        let [bridge, shrine, ford] = [(10, 1), (11, 2), (12, 2)];
        let mut party = Party::default();
        let hp = |party: &Party| party.current_hp(&BTreeMap::new(), mira, WHOLE).hp;
        // What the campaign has, and what of it is in the session that the DM plays.
        let happened = |party: &mut Party, history: Option<&Told>, now: bool| {
            let history = history.map_or(&[][..], std::slice::from_ref);
            party.set_story(told(history, now));
        };
        let fight = |(run, order), played, hp| Told {
            played,
            ..Told::fight(run, order, "Fight", &[(mira, (hp, 0))])
        };
        let rested = Told::rest(20, 1);
        let [first, second] = [100, 200].map(|id| Some(Uuid::from_u128(id)));

        // One campaign has the 20 HP. The long rest of another campaign is not this one's.
        party.campaign = first;
        party.set_own(mira, Health::Hp, 20);
        assert_eq!(hp(&party), Some(20));
        party.campaign = second;
        happened(&mut party, Some(&rested), true);
        assert_eq!(hp(&party), Some(30));
        party.campaign = first;
        happened(&mut party, None, true);
        assert_eq!(hp(&party), Some(20), "back in the first campaign");

        // The first long rest, then its Undo.
        happened(&mut party, Some(&rested), true);
        assert_eq!(hp(&party), Some(30));
        happened(&mut party, None, true);
        assert_eq!(hp(&party), Some(20), "Undo of the rest");

        // A fight is newer, also in the next session, which has no fight.
        happened(&mut party, Some(&fight(bridge, None, 5)), true);
        assert_eq!(hp(&party), Some(5));
        happened(&mut party, Some(&fight(bridge, None, 5)), false);
        assert_eq!(
            hp(&party),
            Some(30),
            "the number of before the fight is over"
        );
        party.set_own(mira, Health::Hp, 12);
        assert_eq!(hp(&party), Some(12), "the last thing that happened");
        happened(&mut party, Some(&fight(bridge, None, 5)), true);
        assert_eq!(hp(&party), Some(12));

        // A paused fight goes on. Its new HP is newer, also when the number is the same.
        happened(&mut party, Some(&fight(bridge, Some(4), 8)), true);
        assert_eq!(hp(&party), Some(8));
        party.set_own(mira, Health::Hp, 20);
        assert_eq!(hp(&party), Some(20));
        for (played, after) in [(Some(6), 8), (None, 8), (None, 5)] {
            happened(&mut party, Some(&fight(bridge, played, after)), true);
            assert_eq!(hp(&party), Some(after), "{played:?}");
        }
        happened(&mut party, Some(&fight(bridge, Some(4), 8)), true);
        assert_eq!(hp(&party), Some(20), "nothing happened since");

        // The number stays when its event goes: the DM deletes the last fight, or takes back a rest.
        happened(&mut party, Some(&fight(shrine, None, 8)), true);
        party.set_own(mira, Health::Hp, 32);
        party.end_edit();
        let now = |party: &Party| party.own(mira, Health::Hp).and_then(|own| own.value);
        assert_eq!(now(&party), Some(32));
        happened(&mut party, Some(&fight(bridge, None, 5)), true);
        assert_eq!(now(&party), Some(32), "the fight before it is no newer");
        happened(&mut party, Some(&fight(ford, None, 9)), true);
        assert_eq!(
            hp(&party),
            Some(9),
            "a new fight has the order of the deleted one"
        );
        let rested = Told::rest(20, 3);
        happened(&mut party, Some(&rested), true);
        party.set_own(mira, Health::Hp, 25);
        assert_eq!(hp(&party), Some(25));
        for before in [Some(&fight(bridge, None, 5)), None] {
            happened(&mut party, before, true);
            assert_eq!(
                hp(&party),
                Some(25),
                "the rest went, and nothing newer came"
            );
        }
        happened(&mut party, Some(&fight((13, 4), None, 7)), true);
        assert_eq!(hp(&party), Some(7));
    }

    /// Ctrl+Z goes back over a long rest, one step at a time.
    #[test]
    fn undo_goes_back_over_a_rest_to_the_hp_from_before() {
        let mira = Uuid::from_u128(1);
        let rested = Told::rest(20, 1);
        let mut party = Party {
            campaign: Some(Uuid::from_u128(100)),
            ..Party::default()
        };
        let set = |party: &mut Party, to| {
            party.set_own(mira, Health::Hp, to);
            party.end_edit();
        };
        let hp = |party: &Party| party.current_hp(&BTreeMap::new(), mira, WHOLE).hp;
        let undo = |party: &mut Party| {
            let last = party.acts.next(false).expect("an act").id;
            design::acts::undo(party, |party| &mut party.acts, last)
        };
        let rests = |party: &mut Party, rest: Option<&Told>| {
            let rest = rest.map_or(&[][..], std::slice::from_ref);
            party.set_story(told(rest, true));
        };
        set(&mut party, 20);
        rests(&mut party, Some(&rested));
        assert_eq!(hp(&party), Some(30));
        set(&mut party, 25);
        assert_eq!(hp(&party), Some(25));
        assert_eq!(undo(&mut party), None);
        assert_eq!(hp(&party), Some(30));
        rests(&mut party, None);
        assert_eq!(hp(&party), Some(20), "the Undo of the rest");
        assert_eq!(undo(&mut party), None);
        assert_eq!(hp(&party), Some(30), "the sheet has it again");

        set(&mut party, 20);
        rests(&mut party, Some(&rested));
        let why = undo(&mut party).expect("the rest is newer");
        assert!(why.ends_with("Current HP changed since then."), "{why}");
    }

    #[test]
    fn a_correction_only_changes_the_source_of_the_number_it_sets() {
        let mut party = Party {
            campaign: Some(Uuid::from_u128(100)),
            ..Party::default()
        };
        let record = crate::test_support::sheets::sample_sheet();
        let member = record.definition.splat_id;
        party.reader.members.push((&record).into());
        party
            .reader
            .sheets
            .insert(record.source.character_id.clone(), Arc::new(record));
        let fight = Told::fight(10, 1, "Bridge", &[(member, (40, 3))]);
        party.set_story(told(&[fight], true));
        let line = |party: &Party| party.glances(&BTreeMap::new())[0].facts().remove(0);
        let original = "HP 40/62 · Temp HP 3 · after Bridge";
        assert_eq!(line(&party), original);
        for (value, to, expected) in [
            (
                Health::Temp,
                5,
                "HP 40/62 · after Bridge · Temp HP 5 from the Party page",
            ),
            (
                Health::Hp,
                36,
                "HP 36/62 · from the Party page · Temp HP 3 after Bridge",
            ),
        ] {
            party.set_own(member, value, to);
            party.end_edit();
            assert_eq!(line(&party), expected);
            let last = party.acts.next(false).unwrap().id;
            assert_eq!(
                design::acts::undo(&mut party, |party| &mut party.acts, last),
                None
            );
            assert_eq!(line(&party), original);
        }
    }

    #[test]
    fn hp_that_the_dm_set_is_from_the_party_page_and_not_after_it() {
        let record = crate::test_support::sheets::sample_sheet();
        let mut party = Party {
            campaign: Some(Uuid::from_u128(100)),
            ..Party::default()
        };
        party.set_own(record.definition.splat_id, Health::Hp, 20);
        let line = party.next_fight(&[&record]).unwrap();
        assert!(line.starts_with("Party · HP 20/62"), "{line}");
        assert!(
            !line.contains("after the Party page"),
            "the line says that the HP is from the Party page, which is no event: {line}"
        );
        let glance = Glance {
            hp_from: HpFrom::Page,
            ..Glance::default()
        };
        assert_eq!(
            glance.hp_source().as_deref(),
            Some("from the Party page"),
            "the party bar says where the HP is from"
        );
    }
}
