//! Random play against a small model: one list of what happened, in the order of play. The last
//! thing that gave a hero HP wins.
use super::*;
use splat_campaign::party_hp::{Hp, Own, Sheet, Story};

const SHEET: Sheet = Sheet {
    max: Some(40),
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
    /// The DM sets a hero's HP. After a rest that waits it goes where the rest goes.
    Set(usize, i64, Option<String>),
}
use What::{Fight, Rest, Set};

#[derive(Clone, Debug)]
struct Did {
    event: String,
    sessions: Vec<usize>,
    what: What,
    /// Deleted, or a rest that no longer counts.
    out: bool,
}

impl Did {
    fn new(event: String, session: usize, what: What) -> Self {
        Self {
            event,
            sessions: vec![session],
            what,
            out: false,
        }
    }

    fn gives(&self, hero: usize) -> bool {
        matches!(&self.what, Rest) || matches!(&self.what, Fight(_, hp) if hp[hero].is_some())
    }

    fn sets(&self, hero: usize) -> bool {
        matches!(&self.what, Set(of, ..) if *of == hero)
    }
}

#[derive(Default)]
struct Model {
    list: Vec<Did>,
    /// Rests in sessions that are still to come.
    waiting: Vec<Did>,
    /// The newest session with play.
    played: Option<usize>,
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
        for hero in 0..HEROES {
            if let Some(at) = view.iter().position(|did| did.sets(hero))
                && let Set(.., Some(rest)) = &view[at].what
                && let Some(rest) = view.iter().position(|did| did.event == *rest)
                && rest > at
            {
                view[at..=rest].rotate_left(1);
            }
        }
        view
    }

    fn hp(&self, page: usize, hero: usize) -> Option<i64> {
        let (mut given, mut own) = (SHEET.hp, None);
        for did in self.view(page) {
            if let (Set(_, to, _), true) = (&did.what, did.sets(hero)) {
                own = Some(*to);
            } else if did.gives(hero) {
                own = None;
                if did.sessions.contains(&page) {
                    given = match did.what {
                        Fight(_, hp) => hp[hero],
                        _ => SHEET.max,
                    };
                }
            }
        }
        own.or(given)
    }

    fn play(&mut self, session: usize) {
        let session = session.max(self.played.unwrap_or(0));
        self.list.extend(self.waits(session));
        let waits = |rest: &Did| rest.out || rest.sessions[0] > session;
        self.waiting.retain(waits);
        self.played = Some(session);
    }

    fn set(&mut self, page: usize, hero: usize, to: i64) {
        let last = self.view(page).into_iter().rfind(|did| did.gives(hero));
        self.list.retain(|did| !did.sets(hero));
        let list = self.list.iter();
        let at = last.as_ref().map_or(0, |last| {
            let before = list.take_while(|did| did.event != last.event);
            (before.count() + 1).min(self.list.len())
        });
        let rest = last.filter(|last| last.what == Rest).map(|last| last.event);
        let set = Did::new(String::new(), page, Set(hero, to, rest));
        self.list.insert(at, set);
    }
}

/// The parts of Splat that decide on the number, joined as in `Splat::update_carry`.
#[derive(Default)]
struct Desk {
    book: Book,
    files: BTreeMap<Uuid, (Option<usize>, BTreeMap<Uuid, Hp>)>,
    own: [Option<Own>; HEROES],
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
        self.below(39) as i64 + 1
    }

    fn story(&mut self, page: usize) -> Story {
        let mut plays = self.model.waits(page);
        plays.dedup_by_key(|rest| rest.sessions[0]);
        let plays = plays.iter().map(|rest| id(rest.sessions[0])).collect();
        self.book.plays_next = (Some(id(page)), plays);
        let saved = |run| self.files.get(&run).map(|(played, party)| (*played, party));
        self.book.hp_story(Some(id(page)), rest_id, saved)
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
            steps,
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
        if !to_come {
            // It takes its first order now.
            self.model.play(0);
        }
    }

    /// One act of the DM.
    fn act(&mut self) {
        let page = self.below(SESSIONS);
        let list = self.model.list.iter().enumerate();
        let fights = list.filter_map(|(at, did)| match did.what {
            Fight(run, _) => Some((at, run)),
            _ => None,
        });
        let fights: Vec<_> = fights.collect();
        let old = (!fights.is_empty()).then(|| fights[self.below(fights.len())]);
        let words = match (self.below(8), old) {
            (0, _) => {
                self.fight(page, 100 + self.files.len());
                "a fight".to_owned()
            }
            (1, Some((at, run))) if !self.model.list[at].out => {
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
            (3 | 4, _) => {
                let (hero, to) = (self.below(HEROES), self.hp());
                self.own[hero] = Some(self.story(page).own(id(hero), Some(to)));
                self.model.set(page, hero, to);
                format!("hero {hero} gets {to} HP")
            }
            (5, _) => {
                self.model.play(page);
                "Play".to_owned()
            }
            _ => {
                self.rest(page);
                "the tick of the rest".to_owned()
            }
        };
        self.said.push(format!("session {page}: {words}"));
        let orders = self.own.iter().flatten().map(Own::order);
        self.book.remembered_order = orders.max().unwrap_or(0);
        let played = self.model.played.map_or(0, |played| played + 1);
        self.book.play(&(0..played).map(id).collect::<Vec<_>>());
    }
}

#[test]
fn the_last_thing_that_happened_gives_the_hp() {
    for seed in 0..5000 {
        let mut desk = Desk {
            random: seed,
            ..Desk::default()
        };
        // The first seeds are short, so the first failure is easy to read.
        for _ in 0..3 + seed / 300 {
            desk.act();
            for (page, hero) in (0..SESSIONS).flat_map(|page| [(page, 0), (page, 1)]) {
                let story = desk.story(page);
                let hp = story.start(id(hero), SHEET, [desk.own[hero], None]).hp;
                let (model, said) = (&desk.model, &desk.said);
                assert_eq!(
                    hp,
                    model.hp(page, hero),
                    "seed {seed}, hero {hero} in session {page} after {said:#?}\n{:#?}",
                    model.view(page)
                );
            }
        }
    }
}
