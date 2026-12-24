//! Random play against a small model: one list of what happened, in the order of play. The last
//! thing that gave a hero HP wins, on Party and in each setup of a fight.
use super::*;
use splat_campaign::party_hp::{Carry, Health, Hp, Mark, Own, Sheet, Story};

const SHEET: Sheet = Sheet {
    max: Some(2_000_000),
    hp: Some(30),
    temp: 0,
};
/// The oldest is first.
const SESSIONS: usize = 4;
const HEROES: usize = 2;

#[derive(Clone, Debug, PartialEq)]
enum What {
    Rest,
    /// The run, and the HP of each hero who was in it.
    Fight(usize, [Option<i64>; HEROES]),
    /// The DM sets a hero's HP.
    Set(Where, usize, Number),
}

#[derive(Clone, Debug, PartialEq)]
struct Number {
    /// None: the sheet has the number.
    to: Option<i64>,
    /// After a rest that waits it goes where the rest goes.
    rest: Option<String>,
    /// The time of the number that Party had then.
    party: Option<usize>,
    /// What Party gave before the DM's numbers in this setup.
    before: Option<i64>,
    /// Another number took its place, or the DM took it away.
    over: bool,
}

/// On Party, or in this setup only.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Where {
    Party,
    Setup(usize),
}
use What::{Fight, Rest, Set};

#[derive(Clone, Debug)]
struct Did {
    /// A later act of the DM has a larger number.
    time: usize,
    event: String,
    sessions: Vec<usize>,
    what: What,
    /// Deleted, or a rest that no longer counts.
    out: bool,
    /// A rest of a session that was over. It has no order: it ends no number of the DM.
    by_hand: bool,
}

impl Did {
    fn new(event: String, session: usize, what: What) -> Self {
        Self {
            time: 0,
            event,
            sessions: vec![session],
            what,
            out: false,
            by_hand: false,
        }
    }

    fn gives(&self, hero: usize) -> bool {
        self.what == Rest && !self.by_hand
            || matches!(&self.what, Fight(_, hp) if hp[hero].is_some())
    }

    fn sets(&self, at: Where, hero: usize) -> Option<&Number> {
        match &self.what {
            Set(own, of, number) if (*own, *of) == (at, hero) => Some(number),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Model {
    list: Vec<Did>,
    /// Rests in sessions that are still to come.
    waiting: Vec<Did>,
    /// The newest session with play.
    played: Option<usize>,
    time: usize,
    /// The number of each sheet, and when it got that.
    sheets: [(Option<i64>, usize); HEROES],
}

impl Model {
    /// The rests that count when the DM plays `page`, the oldest session first.
    fn waits(&self, page: usize) -> Vec<Did> {
        let mut waits = self.waiting.clone();
        waits.retain(|rest| !rest.out && rest.sessions[0] <= page);
        waits.sort_by_key(|rest| rest.sessions[0]);
        waits
    }

    fn view(&self, page: usize) -> Vec<Did> {
        let mut view = self.list.clone();
        view.retain(|did| !did.out);
        view.extend(self.waits(page));
        for did in self.list.iter().filter(|did| !did.out) {
            if let Set(
                ..,
                Number {
                    rest: Some(rest), ..
                },
            ) = &did.what
                && let Some(at) = view.iter().position(|other| other.time == did.time)
                && let Some(rest) = view.iter().position(|did| did.event == *rest)
                && rest > at
            {
                view[at..=rest].rotate_left(1);
            }
        }
        view
    }

    /// What Party shows, whether the sheet has it, and the time of the DM's number.
    fn party(&self, page: usize, hero: usize) -> (Option<i64>, bool, Option<usize>) {
        let sheet = self.sheets[hero].0;
        let (mut given, mut own) = (None, None);
        for did in self.view(page) {
            if let Some(number) = did.sets(Where::Party, hero).filter(|number| !number.over) {
                own = Some((number.to, did.time));
            } else if did.gives(hero) || did.by_hand {
                if !did.by_hand {
                    own = None;
                }
                if did.sessions.contains(&page) {
                    given = match did.what {
                        Fight(_, hp) => hp[hero],
                        _ => SHEET.max,
                    };
                }
            }
        }
        match own {
            Some((to, time)) => (to.or(sheet), to.is_none(), Some(time)),
            None => (given.or(sheet), given.is_none(), None),
        }
    }

    /// What a setup or Party shows.
    fn hp(&self, page: usize, at: Where, hero: usize) -> Option<i64> {
        let own = self.own(page, at, hero);
        own.map_or(self.party(page, hero).0, |own| own.to)
    }

    /// The DM's number there. A setup shows Party's number until it has its own, and again after
    /// something newer.
    fn own(&self, page: usize, at: Where, hero: usize) -> Option<Number> {
        let (_, on_sheet, number) = self.party(page, hero);
        let view = self.view(page);
        // Nothing gave the hero HP after this act.
        let counts = |at: &usize| !view[*at..].iter().any(|did| did.gives(hero));
        let of = |did: &Did| did.sets(at, hero).is_some_and(|number| !number.over);
        let own = view.iter().position(of).filter(counts)?;
        let (own, time) = (view[own].sets(at, hero).unwrap(), view[own].time);
        let seen =
            |did: &Did| did.sets(Where::Party, hero).is_some() && Some(did.time) == own.party;
        let seen = view.iter().position(seen).filter(counts);
        let same = number == seen.map(|at| view[at].time);
        let old = on_sheet && self.sheets[hero].1 > time;
        (same && !old).then(|| own.clone())
    }

    fn play(&mut self, session: usize) {
        let session = session.max(self.played.unwrap_or(0));
        self.list.extend(self.waits(session));
        let waits = |rest: &Did| rest.out || rest.sessions[0] > session;
        self.waiting.retain(waits);
        self.played = Some(session);
    }

    fn by_hand(&self) -> Option<&Did> {
        self.list.iter().find(|did| did.by_hand && !did.out)
    }

    /// The rest by hand of this session takes an order when the DM plays the session. A fight there
    /// comes after the rest, so then it takes none.
    fn orders_by_hand(&self, page: usize) -> Option<Uuid> {
        let fight = |did: &Did| !did.out && matches!(did.what, Fight(..));
        let mut list = self.list.iter();
        let fought = list.any(|did| fight(did) && did.sessions.contains(&page));
        let rest = self.by_hand().filter(|_| !fought)?;
        (rest.sessions == [page]).then(|| id(page))
    }

    fn takes_order(&mut self, event: &str) {
        let at = self.list.iter().position(|did| did.event == event).unwrap();
        let rest = self.list.remove(at);
        self.list.push(Did {
            by_hand: false,
            ..rest
        });
    }

    /// Makes a place for a number: after the last act that gave the hero HP. Its time is the key.
    fn place(&mut self, page: usize, own: Where, hero: usize) -> usize {
        let last = self.view(page).into_iter().rfind(|did| did.gives(hero));
        let first = self.own(page, own, hero);
        let before = first.map_or(self.party(page, hero).0, |first| first.before);
        let waits = |did: &Did| self.waiting.iter().any(|rest| rest.event == did.event);
        if let Some(rest) = self.by_hand()
            && !last.as_ref().is_some_and(waits)
        {
            // The number is newer than all that happened, and than this rest.
            let (rest, mut list) = (rest.event.clone(), self.list.iter());
            let last = list.rfind(|did| !did.out && !did.by_hand && !matches!(did.what, Set(..)));
            let time = self.place_after(last.cloned(), own, hero, before);
            let mut list = self.list.iter_mut();
            if let Set(.., number) = &mut list.find(|did| did.time == time).unwrap().what {
                number.rest = Some(rest);
            }
            return time;
        }
        self.place_after(last, own, hero, before)
    }

    fn place_after(
        &mut self,
        last: Option<Did>,
        own: Where,
        hero: usize,
        before: Option<i64>,
    ) -> usize {
        let mut list = self.list.iter().filter(|did| !did.out);
        let party = list.find_map(|did| {
            let number = did.sets(Where::Party, hero)?;
            (!number.over).then_some(did.time)
        });
        let list = self.list.iter();
        let at = last.as_ref().map_or(0, |last| {
            let before = list.take_while(|did| did.event != last.event);
            (before.count() + 1).min(self.list.len())
        });
        let number = Number {
            to: None,
            rest: last.filter(|last| last.what == Rest).map(|last| last.event),
            party,
            before,
            over: true,
        };
        self.time += 1;
        let set = Did {
            time: self.time,
            ..Did::new(String::new(), 0, Set(own, hero, number))
        };
        self.list.insert(at, set);
        self.time
    }

    /// The hero has no number of the DM there.
    fn clear(&mut self, own: Where, hero: usize) {
        for did in &mut self.list {
            if let Set(at, of, number) = &mut did.what
                && (*at, *of) == (own, hero)
            {
                number.over = true;
            }
        }
    }

    /// The number in the place of this time counts, and no other one of the same hero.
    fn set(&mut self, time: usize, own: Where, hero: usize, to: Option<i64>) {
        self.clear(own, hero);
        let mut list = self.list.iter_mut();
        let did = list.find(|did| did.time == time).unwrap();
        if let Set(.., number) = &mut did.what {
            (number.to, number.over) = (to, false);
        }
    }

    /// The setup has this number now. The number that Party shows, or gave before the DM's numbers,
    /// is none of its own.
    fn in_setup(&mut self, page: usize, time: usize, setup: usize, hero: usize, to: Option<i64>) {
        let mut sets = (self.list.iter()).filter(|did| did.time == time);
        let before = sets.find_map(|did| did.sets(Where::Setup(setup), hero)?.before);
        match self.party(page, hero).0 == to || before == to {
            true => self.clear(Where::Setup(setup), hero),
            false => self.set(time, Where::Setup(setup), hero, to),
        }
    }
}

/// A setup keeps the HP of the heroes in its file, each with how far it read the story. A hero can
/// come late.
#[derive(Default)]
struct Setup {
    heroes: [Option<(Health, Mark)>; HEROES],
    /// The numbers that Undo brings back.
    undo: Vec<(usize, Option<i64>)>,
    /// The hero whose sheet gives the HP, with the number from before and its time.
    live: Option<(usize, Option<i64>, usize)>,
}

impl Setup {
    fn put(&mut self, hero: usize, to: Option<i64>) {
        let was = &mut self.heroes[hero].as_mut().unwrap().0[0];
        if *was != to {
            self.undo.push((hero, std::mem::replace(was, to)));
        }
    }
}

/// The parts of Splat that decide on the number.
#[derive(Default)]
struct Desk {
    book: Book,
    files: BTreeMap<Uuid, (Option<usize>, BTreeMap<Uuid, Hp>)>,
    own: [Option<Own>; HEROES],
    setups: Vec<Setup>,
    /// The setup in the window.
    open: Option<usize>,
    model: Model,
    said: Vec<String>,
    random: u64,
}

fn id(at: usize) -> Uuid {
    Uuid::from_u128(at as u128 + 1)
}

fn rest_id(event: &str) -> Uuid {
    let mix = |all: u128, byte| all.wrapping_mul(257) + u128::from(byte);
    Uuid::from_u128(event.bytes().fold(0, mix))
}

impl Desk {
    fn below(&mut self, end: usize) -> usize {
        self.random = self.random.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.random ^ (self.random >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        ((mixed ^ (mixed >> 27)) >> 8) as usize % end
    }

    fn hp(&mut self) -> i64 {
        // So many that the DM does not set the same number two times.
        self.below(1_000_000) as i64 + 1
    }

    /// The sessions whose rests take their order when the DM plays `page`.
    fn plays(&self, page: usize) -> Vec<Uuid> {
        let mut plays = self.model.waits(page);
        plays.dedup_by_key(|rest| rest.sessions[0]);
        plays.iter().map(|rest| id(rest.sessions[0])).collect()
    }

    fn story(&mut self, page: usize) -> Story {
        let plays = self.plays(page);
        let own = self.own.iter().flatten().map(Own::order);
        let heroes = self
            .setups
            .iter()
            .flat_map(|setup| setup.heroes.iter().flatten());
        let marks = heroes.map(|(_, mark)| mark.order());
        self.book.remembered_order = own.chain(marks).max().unwrap_or(0);
        let saved = |run| self.files.get(&run).map(|(played, party)| (*played, party));
        let over = self.model.by_hand().map(|rest| id(rest.sessions[0]));
        let plays = (over.into_iter().collect(), plays);
        self.book.play_story(Some(id(page)), plays, rest_id, saved)
    }

    fn sheet(&self, hero: usize) -> Sheet {
        let hp = self.model.sheets[hero].0;
        Sheet { hp, ..SHEET }
    }

    /// Party with this session on the page. The setup in the window follows it, but for a hero
    /// with live sync.
    fn look(&mut self, page: usize) -> Carry {
        let party = [0, 1].map(|hero| (id(hero), self.sheet(hero), [self.own[hero], None]));
        let carry = self.story(page).carry(party.into_iter());
        if let Some(at) = self.open {
            let setup = &mut self.setups[at];
            for hero in 0..HEROES {
                let live = setup.live.as_ref().is_some_and(|live| live.0 == hero);
                let Some((now, mark)) = setup.heroes[hero].as_mut().filter(|_| !live) else {
                    continue;
                };
                let given = carry.follow(id(hero), SHEET.max, *now, mark);
                setup.put(hero, given.unwrap().shown[0]);
            }
        }
        carry
    }

    /// Opens a setup, or a new one. The one in the window goes to its file.
    fn open(&mut self, page: usize) -> String {
        self.close(page);
        let at = self.below(3);
        if at >= self.setups.len() {
            let late = self.below(3) == 0;
            self.setups.push(Setup::default());
            let at = self.setups.len() - 1;
            self.joins(at, 0);
            if !late {
                self.joins(at, 1);
            }
        }
        let at = at.min(self.setups.len() - 1);
        self.open = Some(at);
        let file = splat::content::yaml::words(&self.setups[at].heroes).unwrap();
        self.setups[at].heroes = serde_yaml_ng::from_str(&file).unwrap();
        self.setups[at].undo.clear();
        let old = self.below(4) == 0 && self.of_an_older_splat(page, at);
        let which = if old { "old setup" } else { "setup" };
        format!("{which} {at} opens")
    }

    fn joins(&mut self, at: usize, hero: usize) {
        let sheet = [self.sheet(hero).hp, Some(SHEET.temp)];
        let mark = Mark::new(sheet, SHEET.max, [true; 2]);
        self.setups[at].heroes[hero] = Some((sheet, mark));
    }

    /// The file of this setup knows only the order of the last rest.
    fn of_an_older_splat(&mut self, page: usize, at: usize) -> bool {
        let rest = self
            .model
            .view(page)
            .into_iter()
            .rfind(|did| did.what == Rest);
        let event = rest.as_ref().map(|rest| &rest.event);
        // The order of a rest that waits can still grow.
        let mut waiting = self.model.waiting.iter();
        if self.model.by_hand().is_some() || waiting.any(|rest| Some(&rest.event) == event) {
            return false;
        }
        let order = event.map_or(0, |event| {
            let at = self.book.position(event).unwrap();
            self.book.events[at].starting_hp_order()
        });
        let party = [0, 1].map(|hero| (id(hero), self.sheet(hero), [self.own[hero], None]));
        let carry = self.story(page).carry(party.into_iter());
        for hero in 0..HEROES {
            let Some((now, mark)) = &mut self.setups[at].heroes[hero] else {
                continue;
            };
            *mark = carry.old_mark(id(hero), SHEET.max, order);
            let hp = now[0];
            let time = (self.model).place_after(rest.clone(), Where::Setup(at), hero, None);
            self.model.in_setup(page, time, at, hero, hp);
        }
        true
    }

    /// The sync of the setup stops, and the setup goes to its file.
    fn close(&mut self, page: usize) {
        self.stop_sync(page);
        self.look(page);
        self.open = None;
    }

    fn stop_sync(&mut self, page: usize) {
        let Some(at) = self.open else {
            return;
        };
        if let Some((hero, before, time)) = self.setups[at].live.take() {
            let hp = self.setups[at].heroes[hero].unwrap().0[0];
            if hp != before {
                self.model.in_setup(page, time, at, hero, hp);
            }
        }
    }

    /// The sheet of a hero gets a number, from Party or on the sheet itself.
    fn sheet_gets(&mut self, page: usize, hero: usize, to: i64) {
        let story = self.story(page);
        let own = story.holds(id(hero)).then(|| story.own(id(hero), None));
        self.own[hero] = own;
        let time = self.model.place(page, Where::Party, hero);
        self.model.sheets[hero] = (Some(to), time);
        match own {
            Some(_) => self.model.set(time, Where::Party, hero, None),
            None => self.model.clear(Where::Party, hero),
        }
        if let Some(at) = self.open {
            let setup = &mut self.setups[at];
            if setup.live.as_ref().is_some_and(|live| live.0 == hero) {
                setup.heroes[hero].as_mut().unwrap().0[0] = Some(to);
            }
        }
    }

    /// One act of the DM in the setup in the window.
    fn in_setup(&mut self, page: usize, at: usize) -> String {
        let hero = self.below(HEROES);
        if self.setups[at].heroes[hero].is_none() {
            self.joins(at, hero);
            return format!("hero {hero} joins setup {at}");
        }
        let live = self.setups[at].live.as_ref().map(|live| live.0);
        match self.below(5) {
            0 if live.is_some() => {
                self.stop_sync(page);
                format!("the sync of setup {at} stops")
            }
            0 => {
                let time = self.model.place(page, Where::Setup(at), hero);
                let sheet = self.sheet(hero).hp;
                let setup = &mut self.setups[at];
                let hp = &mut setup.heroes[hero].as_mut().unwrap().0[0];
                setup.live = Some((hero, std::mem::replace(hp, sheet), time));
                setup.undo.clear();
                format!("setup {at} syncs hero {hero}")
            }
            _ if live == Some(hero) => "nothing".to_owned(),
            1 | 2 => {
                let Some((hero, to)) = self.setups[at].undo.pop() else {
                    return "nothing to undo".to_owned();
                };
                let hp = &mut self.setups[at].heroes[hero].as_mut().unwrap().0[0];
                if *hp != to {
                    *hp = to;
                    let time = self.model.place(page, Where::Setup(at), hero);
                    self.model.in_setup(page, time, at, hero, to);
                }
                format!("Undo gives hero {hero} {to:?} HP in setup {at}")
            }
            _ => {
                let to = Some(self.hp());
                self.setups[at].put(hero, to);
                let time = self.model.place(page, Where::Setup(at), hero);
                self.model.in_setup(page, time, at, hero, to);
                format!("hero {hero} gets {to:?} HP in setup {at}")
            }
        }
    }

    fn fight(&mut self, page: usize, run: usize) {
        let hp = [0; HEROES].map(|_| (self.below(3) > 0).then(|| self.hp()));
        let party = (0..HEROES).filter_map(|hero| Some((id(hero), (hp[hero]?, 0))));
        let steps = self
            .files
            .get(&id(run))
            .map_or(1, |file| file.0.unwrap() + 1);
        self.files.insert(id(run), (Some(steps), party.collect()));
        self.story(page);
        let fact = RunFact {
            id: id(run),
            copied_from: None,
            name: "Fight".into(),
            round: steps as u64,
            state: RunState::Running,
            act: RunAct::Done(steps as u64),
            past_outcomes: Default::default(),
        };
        self.book.record_run(&fact, Some(id(page)), true);
        let event = self.book.of_run(id(run)).next().unwrap().1.id.clone();
        self.model.play(page);
        let list = &mut self.model.list;
        let mut fight = Did::new(event, page, Fight(run, hp));
        if let Some(old) = list.iter().position(|did| did.event == fight.event) {
            fight.sessions.extend(list.remove(old).sessions);
        }
        list.push(fight);
    }

    /// The DM writes a rest in the file of the Timeline, in a session that is over.
    fn rest_by_hand(&mut self, page: usize) -> String {
        let model = &self.model;
        let mut all = model.waiting.iter().chain(&model.list);
        let has = |did: &Did| matches!(did.what, Rest | Fight(..)) && did.sessions.contains(&page);
        if model.played.is_none_or(|played| page > played)
            || model.by_hand().is_some()
            || all.any(has)
        {
            return "nothing".to_owned();
        }
        let event = self.book.add(Kind::LongRest, Some(id(page)));
        self.book.edit_event(&event, |event| event.restores = true);
        let rest = Did {
            by_hand: true,
            ..Did::new(event, page, Rest)
        };
        self.model.list.insert(0, rest);
        "a rest by hand".to_owned()
    }

    /// The first press counts the rest of the session, and the next one takes that back.
    fn rest(&mut self, page: usize) {
        let to_come = self.model.played.is_none_or(|played| page > played);
        let of_page = |did: &Did| did.what == Rest && did.sessions == [page];
        let Model { list, waiting, .. } = &mut self.model;
        let mut all = waiting.iter_mut().chain(list.iter_mut());
        let event = match all.find(|did| of_page(did)) {
            Some(rest) => {
                rest.out = !rest.out;
                rest.event.clone()
            }
            None => {
                let event = self.book.add(Kind::LongRest, Some(id(page)));
                waiting.push(Did::new(event.clone(), page, Rest));
                event
            }
        };
        let counts = !self.book.events[self.book.position(&event).unwrap()].restores;
        self.book.set_restores(&event, counts, to_come);
        if counts && self.model.by_hand().is_some_and(|rest| rest.event == event) {
            self.model.takes_order(&event);
        }
        if !to_come {
            // It takes its first order now.
            self.model.play(0);
        }
    }

    /// One act of the DM.
    fn act(&mut self) {
        let page = self.below(SESSIONS);
        self.look(page);
        let list = self.model.list.iter().enumerate();
        let fights = list.filter_map(|(at, did)| match did.what {
            Fight(run, _) => Some((at, run)),
            _ => None,
        });
        let fights: Vec<_> = fights.collect();
        let old = (!fights.is_empty()).then(|| fights[self.below(fights.len())]);
        let words = match (self.below(16), old) {
            (0, _) => {
                self.close(page);
                self.fight(page, 100 + self.files.len());
                "a fight".to_owned()
            }
            (1, Some((at, run))) if !self.model.list[at].out => {
                self.close(page);
                self.fight(page, run);
                "a fight goes on".to_owned()
            }
            (2, Some((at, _))) => {
                let did = &mut self.model.list[at];
                did.out = !did.out;
                let act = self.book.acts.of(&did.event).map(|act| act.id);
                assert!(match did.out {
                    true => self.book.remove(&did.event, &[]),
                    false => self.book.undo(act.unwrap()),
                });
                format!("a fight is deleted: {}", did.out)
            }
            (3, _) => {
                let (hero, to) = (self.below(HEROES), self.hp());
                self.own[hero] = Some(self.story(page).own(id(hero), Some(to)));
                let time = self.model.place(page, Where::Party, hero);
                self.model.set(time, Where::Party, hero, Some(to));
                format!("hero {hero} gets {to} HP")
            }
            (4, _) => {
                let (hero, to) = (self.below(HEROES), self.hp());
                self.sheet_gets(page, hero, to);
                format!("the sheet of hero {hero} gets {to} HP")
            }
            (8, _) => self.open(page),
            (9, _) => {
                self.close(page);
                "the setup closes".to_owned()
            }
            (10..15, _) => match self.open {
                Some(at) => self.in_setup(page, at),
                None => self.open(page),
            },
            (5, _) => {
                let by_hand = self.model.orders_by_hand(page);
                let plays = self.plays(page).into_iter().chain(by_hand);
                assert!(self.book.play(&plays.collect::<Vec<_>>()));
                self.model.play(page);
                if by_hand.is_some() {
                    let rest = self.model.by_hand().unwrap().event.clone();
                    self.model.takes_order(&rest);
                }
                "Play".to_owned()
            }
            (15, _) => self.rest_by_hand(page),
            _ => {
                self.rest(page);
                "the tick of the rest".to_owned()
            }
        };
        self.said.push(format!("session {page}: {words}"));
        self.look(page);
    }
}

#[test]
fn the_last_thing_that_happened_gives_the_hp() {
    for seed in 0..5000 {
        let mut desk = Desk {
            random: seed,
            ..Desk::default()
        };
        desk.model.sheets = [(SHEET.hp, 0); HEROES];
        // The first seeds are short, so the first failure is easy to read.
        for _ in 0..3 + seed / 300 {
            desk.act();
            for (page, hero) in (0..SESSIONS).flat_map(|page| [(page, 0), (page, 1)]) {
                let carry = desk.look(page);
                let party = carry.hp(id(hero), None).and_then(|([hp, _], _)| hp);
                let setup = desk.open.and_then(|at| {
                    let setup = &desk.setups[at];
                    let live = setup.live.as_ref().is_some_and(|live| live.0 == hero);
                    let (hp, _) = setup.heroes[hero].filter(|_| !live)?;
                    Some((Where::Setup(at), hp[0]))
                });
                for (at, hp) in [Some((Where::Party, party)), setup].into_iter().flatten() {
                    let (model, said) = (&desk.model, &desk.said);
                    assert_eq!(
                        hp,
                        model.hp(page, at, hero),
                        "seed {seed}, {at:?}, hero {hero} in session {page} after {said:#?}\n{:#?}",
                        model.view(page)
                    );
                }
            }
        }
    }
}
