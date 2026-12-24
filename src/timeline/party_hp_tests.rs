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
    /// The DM sets a hero's HP. After a rest that waits it goes where the rest goes.
    Set(Where, usize, i64, Option<String>),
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
}

impl Did {
    fn new(event: String, session: usize, what: What) -> Self {
        Self {
            time: 0,
            event,
            sessions: vec![session],
            what,
            out: false,
        }
    }

    fn gives(&self, hero: usize) -> bool {
        matches!(&self.what, Rest) || matches!(&self.what, Fight(_, hp) if hp[hero].is_some())
    }

    fn sets(&self, at: Where, hero: usize) -> bool {
        matches!(&self.what, Set(own, of, ..) if (*own, *of) == (at, hero))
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
            if let Set(own, hero, _, Some(rest)) = &did.what
                && let Some(at) = view.iter().position(|did| did.sets(*own, *hero))
                && let Some(rest) = view.iter().position(|did| did.event == *rest)
                && rest > at
            {
                view[at..=rest].rotate_left(1);
            }
        }
        view
    }

    /// What a setup or Party shows. A setup shows Party's number until it has its own.
    fn hp(&self, page: usize, at: Where, hero: usize) -> Option<i64> {
        let (mut given, mut own) = (SHEET.hp, None);
        let mut time = 0;
        for did in self.view(page) {
            if let Set(.., to, _) = did.what
                && (did.sets(at, hero) || did.sets(Where::Party, hero))
            {
                if own.is_none() || did.time > time {
                    (own, time) = (Some(to), did.time);
                }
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

    fn set(&mut self, page: usize, own: Where, hero: usize, to: i64) {
        let last = self.view(page).into_iter().rfind(|did| did.gives(hero));
        self.list.retain(|did| !did.sets(own, hero));
        let list = self.list.iter();
        let at = last.as_ref().map_or(0, |last| {
            let before = list.take_while(|did| did.event != last.event);
            (before.count() + 1).min(self.list.len())
        });
        let rest = last.filter(|last| last.what == Rest).map(|last| last.event);
        self.time += 1;
        let set = Did {
            time: self.time,
            ..Did::new(String::new(), page, Set(own, hero, to, rest))
        };
        self.list.insert(at, set);
    }
}

/// A setup keeps the HP of the heroes in its file, each with how far it read the story.
type Setup = [(Health, Mark); HEROES];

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

    fn story(&mut self, page: usize) -> Story {
        let mut plays = self.model.waits(page);
        plays.dedup_by_key(|rest| rest.sessions[0]);
        let plays = plays.iter().map(|rest| id(rest.sessions[0])).collect();
        let played: Vec<_> = (0..self.model.played.map_or(0, |at| at + 1))
            .map(id)
            .collect();
        let own = self.own.iter().flatten().map(Own::order);
        let marks = self.setups.iter().flatten().map(|(_, mark)| mark.order());
        let remembered = own.chain(marks).max().unwrap_or(0);
        let saved = |run| self.files.get(&run).map(|(played, party)| (*played, party));
        self.book
            .play_story(Some(id(page)), (&played, plays), remembered, rest_id, saved)
    }

    /// Party with this session on the page. The setup in the window follows it.
    fn look(&mut self, page: usize) -> Carry {
        let party = [0, 1].map(|hero| (id(hero), SHEET, [self.own[hero], None]));
        let carry = self.story(page).carry(party.into_iter());
        if let Some(at) = self.open {
            for (hero, (now, mark)) in self.setups[at].iter_mut().enumerate() {
                let given = carry.follow(id(hero), SHEET.max, *now, mark);
                *now = given.unwrap().shown;
            }
        }
        carry
    }

    /// Opens a setup, or a new one. The one in the window goes to its file.
    fn open(&mut self) -> String {
        let at = self.below(3);
        if at >= self.setups.len() {
            let sheet = [SHEET.hp, Some(SHEET.temp)];
            let mark = Mark::new(sheet, SHEET.max, [true; 2]);
            self.setups.push([(sheet, mark); HEROES]);
        }
        let at = at.min(self.setups.len() - 1);
        let file = serde_yaml_ng::to_string(&self.setups[at]).unwrap();
        self.setups[at] = serde_yaml_ng::from_str(&file).unwrap();
        self.open = Some(at);
        format!("setup {at} opens")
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
        self.look(page);
        let list = self.model.list.iter().enumerate();
        let fights = list.filter_map(|(at, did)| match did.what {
            Fight(run, _) => Some((at, run)),
            _ => None,
        });
        let fights: Vec<_> = fights.collect();
        let old = (!fights.is_empty()).then(|| fights[self.below(fights.len())]);
        let words = match (self.below(12), old) {
            (0, _) => {
                self.open = None;
                self.fight(page, 100 + self.files.len());
                "a fight".to_owned()
            }
            (1, Some((at, run))) if !self.model.list[at].out => {
                self.open = None;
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
                self.model.set(page, Where::Party, hero, to);
                format!("hero {hero} gets {to} HP")
            }
            (8, _) => self.open(),
            (9, _) => {
                self.open = None;
                "the setup closes".to_owned()
            }
            (10 | 11, _) => match self.open {
                Some(at) => {
                    let (hero, to) = (self.below(HEROES), self.hp());
                    self.setups[at][hero].0[0] = Some(to);
                    self.model.set(page, Where::Setup(at), hero, to);
                    format!("hero {hero} gets {to} HP in setup {at}")
                }
                None => self.open(),
            },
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
        // The first seeds are short, so the first failure is easy to read.
        for _ in 0..3 + seed / 300 {
            desk.act();
            for (page, hero) in (0..SESSIONS).flat_map(|page| [(page, 0), (page, 1)]) {
                let carry = desk.look(page);
                let party = carry.hp(id(hero), None).map(|((hp, _), _)| hp);
                let setup = desk.open.map(|at| (at, desk.setups[at][hero].0[0]));
                let setup = setup.map(|(at, hp)| (Where::Setup(at), hp));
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
