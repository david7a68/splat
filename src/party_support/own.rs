//! What the DM set on the Party page for a member's HP: Splat's own number, or a number that the
//! sheet has. It counts while nothing newer gave the member HP in this campaign.
use super::linked::{At, Place};
use super::{CurrentHp, Party};
use serde::{Deserialize, Serialize};
use splat_combat::encounter_run::FightRow;
use std::collections::BTreeMap;
use uuid::Uuid;

/// The values that a fight and a rest hold too. Each has its own source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Health {
    Hp,
    Temp,
    Death,
}

/// A fight or a long rest that gave a member HP, as far as it was played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HpEvent {
    pub(super) id: Uuid,
    /// `starting_hp_order` of its event.
    pub(super) order: u64,
    /// `SavedParty::played` of a fight.
    pub(super) played: Option<usize>,
    /// The member's HP and temporary HP in the fight.
    pub(super) hp: Option<(i64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    /// The newest event of the member when the DM set it. It counts until there is a newer one.
    pub(super) after: Option<HpEvent>,
    /// Splat's own number. None when the sheet has the value.
    pub value: Option<i64>,
}

/// Something gave the member HP after `then`. An event that went, such as a deleted fight, is no
/// newer event. An order can come again, so the same order of another event is newer.
/// A rest is no newer than itself: its order can grow while it waits.
pub(super) fn newer(last: Option<HpEvent>, then: Option<HpEvent>) -> bool {
    let order = then.map(|then| then.order);
    last != then
        && last.is_some_and(|last| {
            let same = then.is_some_and(|then| then.id == last.id);
            !(same && last.hp.is_none()) && Some(last.order) >= order
        })
}

/// By campaign and member.
pub type OwnValues = BTreeMap<Uuid, BTreeMap<Uuid, BTreeMap<Health, Own>>>;

impl Health {
    pub(super) const ALL: [Self; 3] = [Self::Hp, Self::Temp, Self::Death];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hp => "Current HP",
            Self::Temp => "Temporary HP",
            Self::Death => "Death saves",
        }
    }
}

impl Party {
    /// What the DM set for this value, while no fight or rest came later.
    pub(super) fn own(&self, member: Uuid, value: Health) -> Option<Own> {
        let own = self.own_record(member, value)?;
        (!newer(self.last_event(member), own.after)).then_some(own)
    }

    /// The same, also after a later event. An Undo of that event brings it back.
    pub(super) fn own_record(&self, member: Uuid, value: Health) -> Option<Own> {
        let members = self.own.get(&self.campaign?)?;
        members.get(&member)?.get(&value).copied()
    }

    /// The highest order that a number of this campaign remembers. A rest in `waiting` still takes
    /// its order when its session is played.
    pub fn remembered_order(&self, campaign: Uuid, waiting: &[Uuid]) -> u64 {
        let members = self
            .own
            .get(&campaign)
            .into_iter()
            .flat_map(BTreeMap::values);
        let after = members
            .flat_map(BTreeMap::values)
            .filter_map(|own| own.after);
        let after = after.filter(|after| !waiting.contains(&after.id));
        after.map(|after| after.order).max().unwrap_or(0)
    }

    /// What gave this member HP last in the whole campaign.
    pub(super) fn last_event(&self, member: Uuid) -> Option<HpEvent> {
        self.history.as_ref()?.event(member)
    }

    /// Tonight's fight or rest holds this member's HP in place of the sheet.
    pub(super) fn held(&self, member: Uuid) -> bool {
        let tonight = self.tonight();
        tonight.is_some_and(|tonight| tonight.event(member).is_some())
    }

    /// The sheet speaks for a value that tonight's fight or rest holds.
    pub(super) fn sheet_own(&self, member: Uuid) -> Option<Own> {
        self.held(member).then(|| Own {
            after: self.last_event(member),
            value: None,
        })
    }

    /// Splat has a number of its own beside the sheet's.
    pub fn splat_only(&self, member: Uuid) -> bool {
        let own = |value| self.own(member, value).and_then(|own| own.value);
        [Health::Hp, Health::Temp]
            .map(own)
            .iter()
            .any(Option::is_some)
    }

    /// Returns what was there.
    pub(super) fn write_own(
        &mut self,
        member: Uuid,
        value: Health,
        to: Option<Own>,
    ) -> Option<Own> {
        let members = self.own.entry(self.campaign?).or_default();
        let own = members.entry(member).or_default();
        let was = match to {
            Some(to) => own.insert(value, to),
            None => own.remove(&value),
        };
        members.retain(|_, own| !own.is_empty());
        self.own.retain(|_, members| !members.is_empty());
        was
    }

    pub fn by_hand_hp(
        &self,
        run: &BTreeMap<Uuid, FightRow>,
        member: &crate::members::Member,
    ) -> CurrentHp {
        let max = member.facts.max_hp;
        self.current_hp(run, member.id, max, max, 0)
    }

    /// The HP and temporary HP that this page gives the next fight.
    pub(super) fn own_hp(&self) -> BTreeMap<Uuid, (i64, i64)> {
        let set = |member: &Uuid| {
            let own = [Health::Hp, Health::Temp].map(|value| self.own(*member, value));
            let mut own = own.into_iter().flatten();
            own.any(|own| own.value.is_some() || self.held(*member))
        };
        let mut all = self.hp_now();
        all.retain(|member, _| set(member));
        all
    }

    /// The HP and temporary HP that the page shows for each member.
    pub(super) fn hp_now(&self) -> BTreeMap<Uuid, (i64, i64)> {
        let none = BTreeMap::new();
        let sheets = self.reader.members.iter();
        let sheets = sheets.filter_map(|member| self.sheet(&member.id));
        let sheets = sheets.map(|r| (r.definition.splat_id, self.sheet_hp(&none, r)));
        let by_hand = self.by_hand.members().iter();
        let by_hand = by_hand.map(|member| (member.id, self.by_hand_hp(&none, member)));
        let all = sheets.chain(by_hand);
        all.filter_map(|(member, now)| Some((member, (now.hp?, now.temp))))
            .collect()
    }

    pub fn in_fight(&self, member: Uuid) -> bool {
        self.in_fight.contains(&member)
    }

    /// The DM sets a number that Splat holds itself. The next fight starts with it.
    pub fn set_own(&mut self, member: Uuid, value: Health, to: i64) {
        if !self.in_fight(member) {
            let own = Own {
                after: self.last_event(member),
                value: Some(to),
            };
            self.change(Place::Own(member, value), At::own(Some(own)));
        }
    }

    /// The sheet's HP takes the place of Splat's own.
    pub fn drop_own(&mut self, member: Uuid) {
        let sheet = self.sheet_own(member);
        for value in [Health::Hp, Health::Temp] {
            let own = self.own(member, value).and_then(|own| own.value);
            if own.is_some() && !self.in_fight(member) {
                self.change(Place::Own(member, value), At::own(sheet));
            }
        }
        self.end_edit();
    }

    pub(super) fn name_of(&self, member: Uuid) -> String {
        let by_hand = self.by_hand.member(member);
        let by_hand = by_hand.map(|member| member.facts.name.clone());
        let sheet = || {
            let (_, id) = self.member_of(member)?;
            Some(self.reader.member_name(&id).to_owned())
        };
        by_hand.or_else(sheet).unwrap_or_default()
    }

    /// The object of the acts: the sheet of a linked member, else the member.
    pub(super) fn own_object(&self, member: Uuid) -> String {
        let sheet = self
            .member_of(member)
            .filter(|_| self.by_hand.member(member).is_none());
        let owner = sheet.and_then(|(_, id)| super::SheetOwner::of(&self.reader, &id));
        owner.map_or_else(|| member.to_string(), super::SheetOwner::object)
    }
}
