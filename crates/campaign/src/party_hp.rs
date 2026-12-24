//! The HP of a party member for a fight in one session that starts now.
//!
//! [`Story`] is the one list of what gave HP: the fights and the rests that count, in the order of
//! play. A number that the DM sets keeps its place in that list ([`Own`]). [`Story::start`] is the
//! only rule. Party shows its answer, and each setup reads the same answer from a [`Carry`]. A
//! number that the DM sets in a setup keeps its place too ([`Mark`]). The fields are private, so no
//! other code can work out a second number.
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
    /// `order`: its place in the order of play, and 0 for a rest that has none. `here`: it is in the
    /// session of the story. A rest without a session never counts.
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
    /// The last rest of the campaign with an order, and each member's last fight since.
    rest: Option<Stamp>,
    fights: BTreeMap<Uuid, Stamp>,
    /// A rest without an order. It ends no number of the DM. A number that the DM sets now is newer
    /// than it, and than each event that has an order.
    unordered: Option<Stamp>,
    /// The same for the session. Only these give HP: the others only end a number of the DM.
    rest_here: bool,
    fights_here: BTreeMap<Uuid, (Uuid, String, Hp)>,
    /// Members who took a long rest on their sheets, each with the fight before it.
    rested: BTreeMap<Uuid, Uuid>,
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
        let last_rest = |of: fn(&Act) -> bool| {
            let mut acts = acts.iter();
            acts.rposition(|act| act.event.played_run().is_none() && of(act))
        };
        let (rest, rest_here) = (last_rest(|act| act.order > 0), last_rest(|act| act.here));
        let stamp = |at: usize, order| Stamp {
            id: rest_id(&acts[at].event.id),
            order,
            played: None,
            hp: None,
        };
        // The order of a rest that takes it at the next play is not in its event yet.
        let orders = acts.iter().map(|act| act.event.starting_hp_order());
        let now = orders.max().unwrap_or(0) + 1;
        let mut story = Self {
            rest: rest.map(|at| stamp(at, acts[at].order)),
            unordered: last_rest(|act| act.order == 0).map(|at| stamp(at, now)),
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
            // Full HP is not known without a maximum.
            None if self.rest_here => Start {
                hp: sheet.max.or(sheet.hp),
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

    /// The place of a number that the DM sets now: it comes after all that happened.
    fn now(&self, member: Uuid) -> Option<Stamp> {
        let last = self.last(member);
        let after = |rest: &Stamp| last.is_none_or(|last| last.order < rest.order);
        self.unordered.filter(after).or(last)
    }

    pub fn own(&self, member: Uuid, value: Option<i64>) -> Own {
        Own {
            after: self.now(member),
            value,
        }
    }

    /// Nothing newer gave the member HP. An event that went, such as a deleted fight, is no newer
    /// event. An order can come again, so the same order of another event is newer. A rest is never
    /// newer than itself: its order can grow while it waits.
    pub fn counts(&self, member: Uuid, own: &Own) -> bool {
        self.nothing_since(member, own.after)
    }

    fn nothing_since(&self, member: Uuid, after: Option<Stamp>) -> bool {
        let Some(last) = self.last(member).filter(|last| Some(*last) != after) else {
            return true;
        };
        after.is_some_and(|after| {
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
        self.rested.clone_from(after);
    }

    /// The fights of the session that Splat cannot read.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// `party`: each member that Party has, with what [`Story::start`] needs.
    pub fn carry(&self, party: impl Iterator<Item = (Uuid, Sheet, [Option<Own>; 2])>) -> Carry {
        let start = |(id, sheet, own)| (id, (sheet, self.start(id, sheet, own), own));
        let mut fights = self.fights_here.values();
        let from = match fights.next() {
            Some((run, ..)) if fights.any(|(other, ..)| other != run) => "several fights",
            Some((_, name, _)) => name,
            None if self.rest_here => "the long rest",
            None => "the Party page",
        };
        Carry {
            from: from.to_owned(),
            party: party.map(start).collect(),
            story: self.clone(),
        }
    }
}

/// What a setup gives the party: the HP that Party shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carry {
    from: String,
    party: BTreeMap<Uuid, (Sheet, Start, [Option<Own>; 2])>,
    story: Story,
}

/// The HP and the temporary HP of a player in a setup.
pub type Health = [Option<i64>; 2];

/// What a player in a setup gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Given {
    /// What Party gives.
    pub party: Health,
    /// What the setup shows: a number that the DM set in it can take the place of Party's.
    pub shown: Health,
    /// Only a rest gave Party's HP.
    pub rested: bool,
}

/// Where the DM saw a number: all that can give the member HP, as it was then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Place {
    /// The last fight or rest.
    after: Option<Stamp>,
    /// The DM's number on Party.
    page: Option<Own>,
    /// The number of the sheet. HP counts down from the maximum: a new maximum gives no HP.
    sheet: Option<i64>,
    /// The fight before the last long rest on the sheet.
    rested: Option<Uuid>,
}

/// A value of a player in a setup. Party gives it until the DM sets it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Value {
    /// What the setup had when it read Party last. Another value now is the DM's.
    shown: Option<i64>,
    at: Place,
    own: Option<SetNumber>,
}

/// A number that the DM set in the setup. Files of an earlier Splat have it as a list of the first
/// two parts, so their order stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SetNumber {
    hp: Option<i64>,
    at: Place,
    /// What Party gave before the DM's first change, and the maximum then. An Undo of the changes
    /// brings both back, and then Party gives the value again.
    #[serde(default)]
    party: Option<(i64, Option<i64>)>,
    /// At the last read the setup had what Party gives, because something newer gave HP.
    #[serde(default)]
    over: bool,
}

/// How far a setup has read the story of one player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    max: Option<i64>,
    /// None: the encounter sets this value, so Party never gives it.
    values: [Option<Value>; 2],
}

impl Mark {
    /// `party`: which values Party gives. The setup has `now` and did not read Party yet.
    pub fn new(now: Health, max: Option<i64>, party: [bool; 2]) -> Self {
        let value = |at: usize| Value {
            shown: now[at],
            at: Place::default(),
            own: None,
        };
        Self {
            max,
            values: [0, 1].map(|at| party[at].then(|| value(at))),
        }
    }

    /// The next event comes after this order.
    pub fn order(&self) -> u64 {
        let values = self.values.iter().flatten();
        let places = values.flat_map(|value| [Some(value.at), value.own.map(|own| own.at)]);
        let after = places.flatten().filter_map(|place| place.after);
        after.map(|stamp| stamp.order).max().unwrap_or(0)
    }
}

/// Known HP with another maximum. One who is whole stays whole.
fn fit(hp: Option<i64>, max: Option<i64>, whole: bool) -> Option<i64> {
    let hp = hp?;
    Some(max.map_or(hp, |max| if whole { max } else { hp.min(max) }))
}

impl Carry {
    /// The HP of a player with this maximum, if it is known, and whether only a rest gave it. A
    /// player that Party does not have gets what a rest in the session gives.
    pub fn hp(&self, player: Uuid, max: Option<i64>) -> Option<(Health, bool)> {
        let Some((sheet, start, _)) = self.party.get(&player) else {
            return self.story.rest_here.then_some(([max, Some(0)], true));
        };
        let whole = matches!(start.from, Source::Rest | Source::Sheet) && start.hp == sheet.max;
        let hp = fit(start.hp, max, whole);
        Some(([hp, Some(start.temp)], start.from == Source::Rest))
    }

    /// The HP of the player's sheet, as [`Self::hp`] gives it to one with this maximum.
    pub fn sheet_hp(&self, player: Uuid, max: Option<i64>) -> Option<i64> {
        let (sheet, ..) = self.party.get(&player)?;
        fit(sheet.hp, max, sheet.hp == sheet.max)
    }

    pub fn from(&self) -> &str {
        &self.from
    }

    pub fn missing(&self) -> &[String] {
        self.story.missing()
    }

    /// The place of HP and of temporary HP now.
    fn places(&self, player: Uuid) -> [Place; 2] {
        let known = self.party.get(&player);
        let sheet = known.map_or([None; 2], |(sheet, ..)| {
            let down = sheet.hp.map(|hp| hp - sheet.max.unwrap_or(0));
            [down, Some(sheet.temp)]
        });
        let page = known.map_or([None; 2], |(.., own)| *own);
        [0, 1].map(|at| Place {
            after: self.story.now(player),
            page: page[at],
            sheet: sheet[at],
            rested: self.story.rested.get(&player).copied(),
        })
    }

    /// Nothing gave the player HP between these places: no fight, no rest, no number on Party. A
    /// number of the sheet is one only while Party shows it.
    fn same(&self, player: Uuid, seen: &Place, now: &Place) -> bool {
        let number = |at: &Place| at.page.filter(|own| self.story.counts(player, own));
        let page = number(now);
        let on_sheet = page.map_or(!self.story.holds(player), |own| own.value.is_none());
        self.story.nothing_since(player, seen.after)
            && page == number(seen)
            && (now.rested.is_none() || now.rested == seen.rested)
            && (!on_sheet || seen.sheet.is_none() || now.sheet == seen.sheet)
    }

    /// The only rule of a setup. A player who has `now` gets what Party gives. A number that the DM
    /// set in the setup stays until something newer gives the player HP: a fight, a rest or a
    /// number on the Party page. The number that Party gives, or gave before the DM's changes, is
    /// none of the DM's: an Undo brings it back. None: Party does not know the player, so nothing
    /// changes.
    pub fn follow(
        &self,
        player: Uuid,
        max: Option<i64>,
        now: Health,
        mark: &mut Mark,
    ) -> Option<Given> {
        let (gives, rested) = self.hp(player, max)?;
        let places = self.places(player);
        let was = std::mem::replace(&mut mark.max, max);
        let (mut party, mut shown) = (now, now);
        for (at, gives) in gives.into_iter().enumerate() {
            let Some(value) = mark.values[at].as_mut().filter(|_| gives.is_some()) else {
                continue;
            };
            if now[at] != value.shown || was != max {
                // The setup had a number of the DM, or what Party gave.
                let party = match value.own.filter(|own| !own.over) {
                    Some(own) => own.party,
                    None => value.shown.map(|hp| (hp, was)),
                };
                let undone = party.is_some_and(|(hp, of)| (Some(hp), of) == (now[at], max));
                value.own = (now[at] != gives && !undone).then_some(SetNumber {
                    hp: now[at],
                    at: value.at,
                    party,
                    over: false,
                });
            }
            value.at = places[at];
            value.shown = gives;
            if let Some(own) = &mut value.own {
                own.over = !self.same(player, &own.at, &value.at);
                if !own.over {
                    value.shown = own.hp;
                }
            }
            (party[at], shown[at]) = (gives, value.shown);
        }
        Some(Given {
            party,
            shown,
            rested,
        })
    }

    /// A setup of an older Splat knows only the order of the last rest. Its HP is a number that the
    /// DM set after that rest.
    pub fn old_mark(&self, player: Uuid, max: Option<i64>, rest: u64) -> Mark {
        let after = Stamp {
            id: Uuid::nil(),
            order: rest + 1,
            played: None,
            hp: None,
        };
        let mut mark = Mark::new([None; 2], max, [true; 2]);
        for (value, place) in mark.values.iter_mut().flatten().zip(self.places(player)) {
            let after = Some(after);
            value.at = Place { after, ..place };
        }
        mark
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
