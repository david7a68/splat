//! What the DM set on the Party page for a member's HP: Splat's own number, or a number that the
//! sheet has. It holds until the member's next fight or rest.
use super::linked::{At, Place};
use super::{CurrentHp, Party, Stamp};
use serde::{Deserialize, Serialize};
use splat_campaign::encounter_run::FightRow;
use std::collections::BTreeMap;
use uuid::Uuid;

/// The values that a fight and a rest hold too. Each has its own source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Health {
    Hp,
    Temp,
    Death,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    /// The rest and the fight that it came after.
    pub(super) after: Option<Stamp>,
    /// Splat's own number. None when the sheet has the value.
    pub value: Option<i64>,
    /// A later fight or rest took its place. It stays over in the next session, which has none.
    #[serde(default)]
    over: bool,
}

impl Own {
    pub(super) fn new(after: Option<Stamp>, value: Option<i64>) -> Self {
        Self {
            after,
            value,
            over: false,
        }
    }
}

pub type OwnValues = BTreeMap<Uuid, BTreeMap<Health, Own>>;

impl Health {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hp => "Current HP",
            Self::Temp => "Temporary HP",
            Self::Death => "Death saves",
        }
    }
}

impl Party {
    pub(super) fn own(&self, member: Uuid, value: Health) -> Option<Own> {
        let own = self.own.get(&member)?.get(&value).copied()?;
        (!own.over).then_some(own)
    }

    /// A fight or a rest that came later takes the place of what the DM set.
    pub(super) fn end_own(&mut self) {
        let members: Vec<_> = self.own.keys().copied().collect();
        for member in members {
            let Some(now) = self.stamp(member) else {
                continue;
            };
            for own in self.own.get_mut(&member).into_iter().flatten() {
                own.1.over = own.1.after != Some(now);
            }
        }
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
        let own = self.own.entry(member).or_default();
        let was = match to {
            Some(to) => own.insert(value, to),
            None => own.remove(&value),
        };
        self.own.retain(|_, own| !own.is_empty());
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
        let none = BTreeMap::new();
        let sheets = self.reader.members.iter();
        let sheets = sheets.filter_map(|member| self.sheet(&member.id));
        let sheets = sheets.map(|r| (r.definition.splat_id, self.sheet_hp(&none, r)));
        let by_hand = self.by_hand.members().iter();
        let by_hand = by_hand.map(|member| (member.id, self.by_hand_hp(&none, member)));
        let set = |member| {
            let own = [Health::Hp, Health::Temp].map(|value| self.own(member, value));
            let mut own = own.into_iter().flatten();
            own.any(|own| own.value.is_some() || self.stamp(member).is_some())
        };
        let all = sheets.chain(by_hand).filter(|(member, _)| set(*member));
        all.filter_map(|(member, now)| Some((member, (now.hp?, now.temp))))
            .collect()
    }

    pub fn in_fight(&self, member: Uuid) -> bool {
        self.in_fight.contains(&member)
    }

    /// The DM sets a number that Splat holds itself. The next fight starts with it.
    pub fn set_own(&mut self, member: Uuid, value: Health, to: i64) {
        if !self.in_fight(member) {
            let own = Own::new(self.stamp(member), Some(to));
            self.change(Place::Own(member, value), At::own(Some(own)));
        }
    }

    /// The sheet's HP takes the place of Splat's own.
    pub fn drop_own(&mut self, member: Uuid) {
        let sheet = self.stamp(member).map(|after| Own::new(Some(after), None));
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
