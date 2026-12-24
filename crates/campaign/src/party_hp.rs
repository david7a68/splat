//! The HP of a party member for a fight in one session that starts now.
//!
//! [`Story`] is the one list of what gave HP: the fights and the rests that count, in the order of
//! play. A number that the DM sets keeps its place in that list ([`Own`]). [`Story::start`] is the
//! only rule. Party shows its answer, and each setup reads the same answer from a [`Carry`]. The
//! fields are private, so no other code can work out a second number.
use crate::timeline::{Event, Kind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// HP and temporary HP.
pub type Hp = (i64, i64);

/// A fight's file: the lines of its log while it can go on, and the HP of its party.
pub type Saved<'a> = (Option<usize>, &'a BTreeMap<Uuid, Hp>);

/// A fight that was played, or a long rest that counts.
pub struct Act<'a> {
    event: &'a Event,
    day: u64,
    order: u64,
    here: bool,
}

impl<'a> Act<'a> {
    /// `order`: its place in the order of play. `here`: it is in the session of the story. A rest
    /// without a session never counts.
    pub fn of(event: &'a Event, day: u64, order: u64, here: bool) -> Option<Self> {
        let rest = event.kind == Kind::LongRest && event.restores && event.session.is_some();
        (rest || event.played_run().is_some()).then_some(Self {
            event,
            day,
            order,
            here,
        })
    }
}

/// A fight or a rest that gave a member HP, as far as it was played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    id: Uuid,
    order: u64,
    played: Option<usize>,
    /// The member's HP in the fight.
    hp: Option<Hp>,
}

/// What the DM set for a value on the Party page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    /// What gave the member HP last when the DM set it. It counts until there is something newer.
    after: Option<Stamp>,
    /// Splat's own number. None when the sheet has the value.
    pub value: Option<i64>,
}

impl Own {
    /// The next event comes after this order.
    pub fn order(&self) -> u64 {
        self.after.map_or(0, |after| after.order)
    }
}

/// The numbers of the sheet, or of the note of a member made by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub max: Option<i64>,
    pub hp: Option<i64>,
    pub temp: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Sheet,
    Fight(String),
    Rest,
    /// The DM set it on the Party page.
    Page,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub hp: Option<i64>,
    pub temp: i64,
    pub from: Source,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Story {
    /// The last rest of the campaign, and each member's last fight since.
    rest: Option<Stamp>,
    fights: BTreeMap<Uuid, Stamp>,
    /// The same for the session. Only these give HP: the others only end a number of the DM.
    rest_here: bool,
    fights_here: BTreeMap<Uuid, (Uuid, String, Hp)>,
    missing: Vec<String>,
}

impl Story {
    /// `saved` reads a fight. It is asked only for the fights that still count.
    pub fn new<'a, 's>(
        acts: impl Iterator<Item = Act<'a>>,
        rest_id: fn(&str) -> Uuid,
        saved: impl Fn(Uuid) -> Option<Saved<'s>>,
    ) -> Self {
        let mut acts: Vec<_> = acts.collect();
        acts.sort_by_key(|act| act.order);
        let last_rest = |here: bool| {
            let mut acts = acts.iter();
            acts.rposition(|act| act.event.played_run().is_none() && (act.here || !here))
        };
        let (rest, rest_here) = (last_rest(false), last_rest(true));
        let mut story = Self {
            rest: rest.map(|at| Stamp {
                id: rest_id(&acts[at].event.id),
                order: acts[at].order,
                played: None,
                hp: None,
            }),
            rest_here: rest_here.is_some(),
            ..Self::default()
        };
        for (at, act) in acts.iter().enumerate() {
            let since = |rest| Some(at) > rest;
            let (all, here) = (since(rest), act.here && since(rest_here));
            let Some(id) = act.event.played_run().filter(|_| all || here) else {
                continue;
            };
            let name = act.event.label(act.day);
            let Some((played, party)) = saved(id) else {
                story.missing.extend(here.then_some(name));
                continue;
            };
            for (&member, &hp) in party {
                if all {
                    let (order, hp) = (act.order, Some(hp));
                    let stamp = Stamp {
                        id,
                        order,
                        played,
                        hp,
                    };
                    story.fights.insert(member, stamp);
                }
                if here {
                    let fight = (id, name.clone(), hp);
                    story.fights_here.insert(member, fight);
                }
            }
        }
        story
    }

    /// The only rule. `own` is what the DM set for HP and for temporary HP.
    pub fn start(&self, member: Uuid, sheet: Sheet, own: [Option<Own>; 2]) -> Start {
        let [hp, temp] = own.map(|own| own.filter(|own| self.counts(member, own)));
        let mut start = match self.fights_here.get(&member) {
            Some((_, name, (hp, temp))) => Start {
                hp: Some(*hp),
                temp: *temp,
                from: Source::Fight(name.clone()),
            },
            None if self.rest_here && sheet.max.is_some() => Start {
                hp: sheet.max,
                temp: 0,
                from: Source::Rest,
            },
            None => Start {
                hp: sheet.hp,
                temp: sheet.temp,
                from: Source::Sheet,
            },
        };
        if let Some(own) = hp {
            let hp = own.value.or(sheet.hp);
            start.hp = hp.map(|hp| hp.min(sheet.max.unwrap_or(hp)));
            start.from = own.value.map_or(Source::Sheet, |_| Source::Page);
        }
        if let Some(own) = temp {
            start.temp = own.value.unwrap_or(sheet.temp);
        }
        start
    }

    /// What gave the member HP last in the campaign.
    fn last(&self, member: Uuid) -> Option<Stamp> {
        self.fights.get(&member).copied().or(self.rest)
    }

    /// A number that the DM sets now: it comes after all that happened.
    pub fn own(&self, member: Uuid, value: Option<i64>) -> Own {
        Own {
            after: self.last(member),
            value,
        }
    }

    /// Nothing newer gave the member HP. An event that went, such as a deleted fight, is no newer
    /// event. An order can come again, so the same order of another event is newer. A rest is never
    /// newer than itself: its order can grow while it waits.
    pub fn counts(&self, member: Uuid, own: &Own) -> bool {
        let Some(last) = self.last(member).filter(|last| Some(*last) != own.after) else {
            return true;
        };
        own.after.is_some_and(|after| {
            let same_rest = last.id == after.id && last.hp.is_none();
            same_rest || last.order < after.order
        })
    }

    /// The session's fight or rest holds this member's HP in place of the sheet.
    pub fn holds(&self, member: Uuid) -> bool {
        self.rest_here || self.fights_here.contains_key(&member)
    }

    pub fn fight_of(&self, member: Uuid) -> Option<Uuid> {
        self.fights_here.get(&member).map(|(run, ..)| *run)
    }

    /// These members took a long rest on their sheets after these fights.
    pub fn rested(&mut self, after: &BTreeMap<Uuid, Uuid>) {
        self.fights_here
            .retain(|member, (run, ..)| after.get(member) != Some(run));
    }

    /// The fights of the session that Splat cannot read.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// `party`: each member that Party has, with what [`Story::start`] needs.
    pub fn carry(&self, party: impl Iterator<Item = (Uuid, Sheet, [Option<Own>; 2])>) -> Carry {
        let start = |(id, sheet, own)| (id, (sheet, self.start(id, sheet, own)));
        let mut fights = self.fights_here.values();
        let from = match fights.next() {
            Some((run, ..)) if fights.any(|(other, ..)| other != run) => "several fights",
            Some((_, name, _)) => name,
            None if self.rest_here => "the long rest",
            None => "the Party page",
        };
        Carry {
            rest: self.rest_here,
            rest_order: self.rest.map_or(0, |rest| rest.order),
            from: from.to_owned(),
            missing: self.missing.clone(),
            party: party.map(start).collect(),
        }
    }
}

/// What a setup gives the party: the HP that Party shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carry {
    rest: bool,
    rest_order: u64,
    from: String,
    missing: Vec<String>,
    party: BTreeMap<Uuid, (Sheet, Start)>,
}

impl Carry {
    /// The HP of a player with this maximum, and whether only a rest gave it. A player that Party
    /// does not have gets what a rest in the session gives.
    pub fn hp(&self, player: Uuid, max: Option<i64>) -> Option<(Hp, bool)> {
        let Some((sheet, start)) = self.party.get(&player) else {
            return max.filter(|_| self.rest).map(|max| ((max, 0), true));
        };
        let hp = start.hp?;
        let whole = matches!(start.from, Source::Rest | Source::Sheet) && start.hp == sheet.max;
        let hp = match max {
            Some(max) if whole => max,
            _ => hp.min(max.unwrap_or(hp)),
        };
        Some(((hp, start.temp), start.from == Source::Rest))
    }

    pub fn from(&self) -> &str {
        &self.from
    }

    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// The party is full, and only the rest of the session gave it that.
    pub fn full(&self) -> bool {
        let given = |start: &Start| matches!(start.from, Source::Fight(_) | Source::Page);
        self.rest && !self.party.values().any(|(_, start)| given(start))
    }

    /// The order of the newest rest, for a setup that knows only the rests up to `known`.
    pub fn rest_after(&self, known: u64) -> Option<u64> {
        Some(self.rest_order).filter(|order| *order > known)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixture {
    use super::*;

    /// A fight that was played, with its party when its file can be read, or a rest that counts.
    #[derive(Clone)]
    pub struct Told {
        pub id: Uuid,
        pub order: u64,
        pub played: Option<usize>,
        pub fight: Option<(&'static str, Option<BTreeMap<Uuid, Hp>>)>,
    }

    impl Told {
        pub fn rest(id: u128, order: u64) -> Self {
            Self {
                id: Uuid::from_u128(id),
                order,
                played: None,
                fight: None,
            }
        }

        pub fn fight(id: u128, order: u64, name: &'static str, party: &[(Uuid, Hp)]) -> Self {
            Self {
                fight: Some((name, Some(party.iter().copied().collect()))),
                ..Self::rest(id, order)
            }
        }
    }

    /// `here`: the session on the page has all of them.
    pub fn told(acts: &[Told], here: bool) -> Story {
        let event = |act: &Told| {
            let mut event = Event::new(act.id.to_string(), Kind::LongRest, Some(Uuid::nil()));
            event.restores = act.fight.is_none();
            event.run = act.fight.as_ref().map(|_| act.id);
            event.title = act.fight.as_ref().map_or("", |(name, _)| name).to_owned();
            event.played_order = act.order;
            event
        };
        let events: Vec<_> = acts.iter().map(event).collect();
        let of = |event| Act::of(event, 1, event.played_order, here);
        let saved = |run| {
            let act = acts.iter().find(|act| act.id == run)?;
            Some((act.played, act.fight.as_ref()?.1.as_ref()?))
        };
        let id = |id: &str| id.parse().unwrap();
        Story::new(events.iter().filter_map(of), id, saved)
    }
}
