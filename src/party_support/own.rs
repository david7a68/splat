//! What the DM set on the Party page for a member's HP: Splat's own number, or a number that the
//! sheet has. It counts while nothing newer gave the member HP in this campaign.
use super::linked::{At, Place};
use super::{CurrentHp, Party};
use serde::{Deserialize, Serialize};
pub use splat_campaign::party_hp::Own;
use splat_campaign::party_hp::Sheet;
use splat_combat::encounter_run::{Carry, FightRow};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The values that a fight and a rest hold too. Each has its own source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Health {
    Hp,
    Temp,
    Death,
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

/// A member made by hand is whole until something gives other HP.
fn note_numbers(member: &crate::members::Member) -> Sheet {
    let max = member.facts.max_hp;
    Sheet {
        max,
        hp: max,
        temp: 0,
    }
}

impl Party {
    /// What the DM set for this value, while no fight or rest came later.
    pub(super) fn own(&self, member: Uuid, value: Health) -> Option<Own> {
        let own = self.own_record(member, value)?;
        self.story().counts(member, &own).then_some(own)
    }

    /// The same, also after a later event. An Undo of that event brings it back.
    pub(super) fn own_record(&self, member: Uuid, value: Health) -> Option<Own> {
        let members = self.own.get(&self.campaign?)?;
        members.get(&member)?.get(&value).copied()
    }

    /// The highest order that a number of this campaign remembers.
    pub fn remembered_order(&self, campaign: Uuid) -> u64 {
        let members = self.own.get(&campaign).into_iter();
        let all = members.flat_map(BTreeMap::values);
        let all = all.flat_map(BTreeMap::values);
        all.map(Own::order).max().unwrap_or(0)
    }

    /// The sheet speaks for a value that tonight's fight or rest holds.
    pub(super) fn sheet_own(&self, member: Uuid) -> Option<Own> {
        let story = self.story();
        story.holds(member).then(|| story.own(member, None))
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
        self.current_hp(run, member.id, note_numbers(member))
    }

    /// What each setup gives the party: the numbers of this page.
    pub(super) fn carry(&self, story: &splat_campaign::party_hp::Story) -> Carry {
        let sheets = self.reader.members.iter();
        let sheets = sheets.filter_map(|member| self.sheet(&member.id));
        let sheets = sheets.map(|r| (r.definition.splat_id, super::sheet_numbers(r)));
        let by_hand = self.by_hand.members().iter();
        let by_hand = by_hand.map(|member| (member.id, note_numbers(member)));
        let all = sheets.chain(by_hand);
        let party = all.map(|(member, sheet)| (member, sheet, self.own_records(member)));
        story.carry(party)
    }

    pub(super) fn own_records(&self, member: Uuid) -> [Option<Own>; 2] {
        [Health::Hp, Health::Temp].map(|value| self.own_record(member, value))
    }

    pub fn in_fight(&self, member: Uuid) -> bool {
        self.in_fight.contains(&member)
    }

    /// The DM sets a number that Splat holds itself. The next fight starts with it.
    pub fn set_own(&mut self, member: Uuid, value: Health, to: i64) {
        if !self.in_fight(member) {
            let own = self.story().own(member, Some(to));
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
