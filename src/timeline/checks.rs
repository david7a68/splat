//! The encounter checks of a journey: its table, its rolls, and a fight that one of them gives.
use super::{Book, Check, DAY, Event, HOUR, Kind, Within, clock_words, covers, read_duration};
use crate::design;
use crate::roll_table::{Per, Table};
use splat::execution::dice::Random;
use std::collections::{BTreeMap, HashMap};

const MOST_CHECKS: usize = 31;
pub const MOST_OFFERS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Start,
    Choose(Option<String>),
    /// Roll these checks. A typed number stands for its roll.
    Roll(Vec<(u64, Option<i64>)>),
    Clear(Check),
    Plan(Planned),
}

/// Put the encounter `name` from the result `check` in the plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub name: String,
    pub check: Check,
}

impl Planned {
    pub fn words(&self) -> String {
        format!("“{}” is in the plan.", self.name)
    }
}

/// A plan line's note of the check that gave its fight.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadMark {
    journey: String,
    at: u64,
    sum: String,
}

pub const ROAD_CHANGED: &str = "Its travel check changed, so this fight follows the last event.";
const ROAD_MARK: &str = "<!-- splat:check ";

pub struct MarkedLine {
    pub words: String,
    pub mark: Option<RoadMark>,
}

/// A plan line without its mark, and the mark.
pub fn marked(line: &str) -> MarkedLine {
    let whole = line
        .split_once(ROAD_MARK)
        .and_then(|(before, rest)| Some((before, rest.split_once("-->")?)));
    let Some((before, (inner, after))) = whole else {
        return MarkedLine {
            words: line.to_owned(),
            mark: None,
        };
    };
    let read = |key: &str| {
        let mut terms = inner.split_whitespace();
        terms.find_map(|term| term.strip_prefix(key)?.strip_prefix('='))
    };
    let mark = (|| {
        Some(RoadMark {
            journey: read("journey")?.to_owned(),
            at: u64::from(read("at")?.parse::<u32>().ok()?),
            sum: read("sum")?.to_owned(),
        })
    })();
    MarkedLine {
        words: format!("{before}{after}"),
        mark,
    }
}

pub fn without_marks(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| marked(line).words)
        .collect()
}

impl RoadMark {
    pub fn new(journey: &str, check: &Check) -> Option<Self> {
        Some(Self {
            journey: journey.to_owned(),
            at: check.at?,
            sum: words_sum(&check.words),
        })
    }

    pub fn comment(&self) -> String {
        format!(
            "{ROAD_MARK}journey={} at={} sum={} -->",
            self.journey, self.at, self.sum
        )
    }

    /// The fight's place inside its journey, or why it follows the last event.
    pub fn place(
        &self,
        events: &[Event],
        session: Option<uuid::Uuid>,
    ) -> Result<Within, &'static str> {
        let of_mark = |event: &&Event| event.id == self.journey && event.kind == Kind::Travel;
        let journey = events.iter().find(of_mark).ok_or(ROAD_CHANGED)?;
        if !journey.is_in(session) {
            return Err(
                "Its journey is in an earlier session, so this fight follows the last event.",
            );
        }
        let same = |check: &Check| check.at == Some(self.at) && words_sum(&check.words) == self.sum;
        if !covers(journey, self.at) || !journey.checks.iter().any(same) {
            return Err(ROAD_CHANGED);
        }
        Ok(Within {
            journey: self.journey.clone(),
            at: self.at,
        })
    }

    pub fn day_words(
        &self,
        events: &[Event],
        starts: &[Option<u64>],
        session: Option<uuid::Uuid>,
    ) -> Option<String> {
        let within = self.place(events, session).ok()?;
        let at = events.iter().position(|event| event.id == within.journey)?;
        let minute = starts.get(at)?.unwrap_or(0) + within.at * HOUR;
        Some(format!(
            "Day {} · {}",
            minute / DAY + 1,
            events[at].label(0)
        ))
    }
}

fn words_sum(words: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(words.as_bytes()))[..16].to_owned()
}

pub fn shown(event: &Event) -> bool {
    event.kind == Kind::Travel && (event.checks_table.is_some() || !event.checks.is_empty())
}

pub fn offered(event: &Event, tables: &[Table]) -> bool {
    event.kind == Kind::Travel && !shown(event) && !tables.is_empty()
}

/// The table for new checks: the only one, else the one that the last journey used.
fn first_table(events: &[Event], id: &str, tables: &[Table]) -> String {
    if let [table] = tables {
        return table.key.clone();
    }
    let journeys = events.iter().rev();
    let last = journeys
        .filter(|event| event.id != id && event.kind == Kind::Travel)
        .find_map(|event| event.checks_table.as_ref().filter(|key| !key.is_empty()));
    let known = |key: &&String| tables.iter().any(|table| table.key == **key);
    last.filter(known).cloned().unwrap_or_default()
}

fn chosen<'a>(event: &Event, tables: &'a [Table]) -> Option<&'a Table> {
    let key = event.checks_table.as_deref();
    let key = key.filter(|key| !key.is_empty())?;
    tables.iter().find(|table| table.key == key)
}

/// The hours of the checks of a journey, or their count when they are too many.
pub fn offsets(length: &str, every: u64) -> Result<Vec<u64>, usize> {
    let Some(minutes) = read_duration(length.trim()) else {
        return Ok(vec![0]);
    };
    let count = minutes.div_ceil(HOUR).div_ceil(every);
    if count > MOST_CHECKS as u64 {
        return Err(count as usize);
    }
    Ok((0..count).map(|at| at * every).collect())
}

fn name(start: Option<u64>, at: u64, per: &Per) -> String {
    let minute = start.unwrap_or(0) + at * HOUR;
    match per {
        Per::Day | Per::NotRead(_) => format!("Day {}", minute / DAY + 1),
        Per::Watch | Per::Hours(_) => clock_words(minute),
    }
}

fn waiting(event: &Event, schedule: &[u64]) -> Vec<u64> {
    let rolled = |at: &u64| event.checks.iter().any(|check| check.at == Some(*at));
    let open = schedule.iter().copied().filter(|at| !rolled(at));
    open.collect()
}

/// Do an act on a journey's checks. Answers whether it changed anything.
pub fn apply(book: &mut Book, id: &str, act: &Act, tables: &[Table]) -> Result<bool, String> {
    let index = book
        .position(id)
        .ok_or("This journey is gone from the Timeline.")?;
    let event = &book.events()[index];
    if event.kind != Kind::Travel {
        return Err("This event is no longer a journey.".into());
    }
    let mut table = event.checks_table.clone();
    let mut rolls = event.checks.clone();
    let (words, label) = match act {
        Act::Start => {
            if !offered(event, tables) {
                return Ok(false);
            }
            table = Some(first_table(book.events(), id, tables));
            ("Encounter checks added to this journey.", "checks".into())
        }
        Act::Choose(Some(key)) => {
            table = Some(key.clone());
            ("Changed the encounter table.", "change table".into())
        }
        Act::Choose(None) if !event.checks.is_empty() => {
            return Err("Clear the results first.".to_owned());
        }
        Act::Choose(None) => {
            table = None;
            (
                "Removed encounter checks.",
                "remove encounter checks".into(),
            )
        }
        Act::Roll(wanted) => {
            let table = chosen(event, tables).ok_or("Choose a table first.")?;
            let schedule = offsets(&event.duration, table.per.hours()).unwrap_or_default();
            let open = waiting(event, &schedule);
            let mut random = Random::seeded(crate::hermetic::new_uuid().as_u128() as u64);
            for (at, typed) in wanted {
                if !open.contains(at) {
                    return Err(
                        "The travel checks changed. Check the journey and roll again.".into(),
                    );
                }
                let (value, row) = table.roll(*typed)?.draw(&mut random)?;
                let row = table.linked_words(value).map_or(row, str::to_owned);
                let later = |check: &Check| check.at.is_some_and(|other| other > *at);
                let place = rolls.iter().position(later).unwrap_or(rolls.len());
                rolls.insert(place, Check::new(*at, format!("{value} · {row}")));
            }
            let rolled = design::count(wanted.len(), "travel check", "travel checks");
            ("Travel checks rolled.", format!("roll {rolled}"))
        }
        Act::Clear(check) => {
            let at = rolls.iter().position(|roll| roll == check);
            rolls.remove(at.ok_or("That check changed on disk.")?);
            ("Check cleared.", format!("clear {}", check.label))
        }
        Act::Plan(_) => return Ok(false),
    };
    if event.checks_table == table && event.checks == rolls {
        return Ok(false);
    }
    book.change(index, words, label, |event| {
        event.checks_table = table;
        event.checks = rolls;
    });
    book.save();
    Ok(true)
}

pub struct View<'a> {
    pub event: &'a Event,
    pub start: Option<u64>,
    pub tables: &'a [Table],
    /// Whether the plan has an encounter; `None` for a name that is no encounter.
    pub planned: &'a dyn Fn(&str) -> Option<bool>,
}

/// The numbers typed for the checks of one journey, and why the last act did nothing.
#[derive(Default)]
pub struct State {
    journey: String,
    typed: BTreeMap<u64, String>,
    /// The check that the problem is about, if it is about one.
    pub problem: Option<(Option<u64>, String)>,
}

impl State {
    pub fn follow(&mut self, journey: &str) {
        if self.journey != journey {
            *self = Self {
                journey: journey.to_owned(),
                ..Default::default()
            };
        }
    }

    pub fn failed(&mut self, act: &Act, error: String) {
        let at = match act {
            Act::Roll(rolls) if rolls.len() == 1 => Some(rolls[0].0),
            _ => None,
        };
        self.problem = Some((at, error));
    }

    pub fn typed(&self, at: u64) -> &str {
        self.typed.get(&at).map_or("", String::as_str)
    }

    pub fn set_typed(&mut self, at: u64, words: &str) {
        self.problem = None;
        self.typed.insert(at, words.to_owned());
    }

    /// The roll of one check: its typed number, else the dice.
    pub fn roll(&mut self, at: u64) -> Option<Act> {
        let typed = self.typed.get(&at).map_or("", |typed| typed.trim());
        let value = design::parse_signed(typed);
        if value.is_none() && !typed.is_empty() {
            self.problem = Some((Some(at), "Type a whole number.".into()));
            return None;
        }
        self.typed.remove(&at);
        Some(Act::Roll(vec![(at, value)]))
    }

    /// The checks that have no result and no typed number.
    pub fn empty(&self, waiting: &[u64]) -> Vec<(u64, Option<i64>)> {
        let empty = |at: &&u64| self.typed(**at).trim().is_empty();
        let empty = waiting.iter().filter(empty);
        empty.map(|at| (*at, None)).collect()
    }
}

/// The checks of a journey as they show.
pub struct Block<'a> {
    pub table: Option<&'a Table>,
    pub rows: Vec<(String, Option<&'a Check>, u64)>,
    /// Results at hours that the journey no longer has.
    pub outside: Vec<(String, &'a Check)>,
    pub blocked: Option<&'static str>,
    pub too_many: Option<usize>,
    pub waiting: Vec<u64>,
}

pub fn block<'a>(view: &View<'a>) -> Block<'a> {
    let table = chosen(view.event, view.tables);
    let per = table.map_or(Per::Day, |table| table.per.clone());
    let every = per.hours();
    let length = read_duration(view.event.duration.trim());
    let blocked = match table {
        None => Some("Choose a table first."),
        Some(table) if table.problem.is_some() => Some("Cannot roll"),
        Some(_) => None,
    };
    let named = |at: u64| match length {
        None if at == 0 => "This journey".to_owned(),
        _ => name(view.start, at, &per),
    };
    let schedule = offsets(&view.event.duration, every);
    let listed = schedule.as_deref().unwrap_or_default();
    let fits = |at: u64| match &schedule {
        Ok(listed) => listed.contains(&at),
        Err(_) => super::check_fits(at, every, length),
    };
    let waiting = waiting(view.event, listed);
    let mut rows: Vec<_> = waiting.iter().map(|&at| (named(at), None, at)).collect();
    let mut outside = Vec::new();
    for check in &view.event.checks {
        match check.at {
            Some(at) if fits(at) => rows.push((named(at), Some(check), at)),
            Some(at) => outside.push((name(view.start, at, &per), check)),
            None => outside.push((check.label.clone(), check)),
        }
    }
    rows.sort_by_key(|(_, _, at)| *at);
    Block {
        table,
        rows,
        outside,
        blocked,
        too_many: schedule.err(),
        waiting,
    }
}

/// The name of each table, with its file or its key where two have one name.
pub fn table_labels(tables: &[Table]) -> Vec<String> {
    let mut names = HashMap::new();
    let mut files = HashMap::new();
    for table in tables {
        *names.entry(table.name()).or_insert(0) += 1;
        *files.entry((table.name(), &table.path)).or_insert(0) += 1;
    }
    let label = |table: &Table| match table.name() {
        name if names[name] == 1 => name.to_owned(),
        name if files[&(name, &table.path)] == 1 => format!("{name} · {}", table.path),
        name => format!("{name} · {} · {}", table.path, table.key),
    };
    tables.iter().map(label).collect()
}

/// The chosen table's label, and its dice.
pub fn table_words(view: &View<'_>) -> (String, Option<String>) {
    if let Some(table) = chosen(view.event, view.tables) {
        let at = view.tables.iter().position(|entry| entry.key == table.key);
        let label = table_labels(view.tables).swap_remove(at.unwrap_or(0));
        let dice = format!("{} {}", table.dice, table.per.words());
        return (label, Some(dice));
    }
    let word = match view.event.checks_table.as_deref() {
        None if !shown(view.event) => "No checks",
        Some(key) if !key.is_empty() => "Table not found",
        _ => "Choose a table",
    };
    (word.to_owned(), None)
}

/// The encounters that a result names, and whether the plan has each.
pub fn offers(check: &Check, view: &View<'_>) -> Vec<(String, bool)> {
    let names = crate::sessions::linked_names(&check.words).into_iter();
    let known = names.filter_map(|name| (view.planned)(&name).map(|planned| (name, planned)));
    known.take(MOST_OFFERS).collect()
}

pub fn span(start: Option<u64>, length: &str) -> Option<String> {
    let start = start?;
    let end = start + read_duration(length.trim()).filter(|minutes| *minutes > 0)?;
    Some(format!("{} to {}", clock_words(start), clock_words(end)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roll_table::RollRow;

    #[test]
    fn w5_d1_a_road_mark_places_the_fight_only_at_the_check_it_read() {
        let session = Some(uuid::Uuid::from_u128(1));
        let mut road = journey("t-road", Some("road"));
        road.set_own_session(session);
        road.duration = "2 days".into();
        road.checks = vec![Check::new(
            24,
            "16 · [[Wolf Pack]] wait near mile 53628.".into(),
        )];
        let mark = RoadMark::new("t-road", &road.checks[0]).unwrap();
        let line = format!("- [[Wolf Pack]] {}", mark.comment());
        let read = marked(&line);
        assert_eq!(
            (read.words.as_str(), read.mark),
            ("- [[Wolf Pack]] ", Some(mark.clone()))
        );
        let read = marked(&format!("{line} Bring silver weapons."));
        assert_eq!(read.words, "- [[Wolf Pack]]  Bring silver weapons.");
        assert_eq!(read.mark, Some(mark.clone()));
        let half = "- [[Wolf Pack]] <!-- splat:check journey=t-road at=24";
        assert_eq!(
            (marked(half).words.as_str(), marked(half).mark),
            (half, None)
        );
        assert_eq!(marked("- [[Wolf Pack]]").mark, None);
        let unread = marked("- [[Wolf Pack]] <!-- splat:check at=x -->");
        assert_eq!(
            (unread.words.as_str(), unread.mark),
            ("- [[Wolf Pack]] ", None),
            "a whole mark that cannot be read is no mark, and no reader shows it"
        );
        let within = super::super::Within {
            journey: "t-road".into(),
            at: 24,
        };
        let day = event_with(Kind::Day);
        let events = |road: &Event| vec![day.clone(), road.clone()];
        let starts = |road: &Event| super::super::clock(&events(road));
        assert_eq!(mark.place(&events(&road), session), Ok(within));
        assert_eq!(
            mark.day_words(&events(&road), &starts(&road), session)
                .as_deref(),
            Some("Day 2 · Travel")
        );
        let mut changed = road.clone();
        changed.checks[0].words = "16 · [[Wolf Pack]] wait near mile 92050.".into();
        let mut cleared = road.clone();
        cleared.checks.clear();
        let mut short = road.clone();
        short.duration = "1 day".into();
        let mut zero = road.clone();
        zero.duration = "0 hours".into();
        zero.checks = vec![Check::new(0, "16 · [[Wolf Pack]] wait.".into())];
        let zero_mark = RoadMark::new("t-road", &zero.checks[0]).unwrap();
        assert!(!covers(&zero, 0) && covers(&road, 0) && !covers(&road, 48));
        let mut unknown = zero.clone();
        unknown.duration = String::new();
        assert!(
            covers(&unknown, 0),
            "the one check of a journey of no known length"
        );
        assert!(zero_mark.place(&events(&unknown), session).is_ok());
        let mut other = road.clone();
        other.set_own_session(Some(uuid::Uuid::from_u128(2)));
        for (case, mark, road, why) in [
            ("rolled again", &mark, changed, OffRoad::Changed),
            ("cleared", &mark, cleared, OffRoad::Changed),
            ("shortened", &mark, short, OffRoad::Changed),
            ("zero long", &zero_mark, zero, OffRoad::Changed),
            ("another session", &mark, other, OffRoad::OtherSession),
        ] {
            assert_eq!(mark.place(&events(&road), session), Err(why), "{case}");
            assert_eq!(
                mark.day_words(&events(&road), &starts(&road), session),
                None,
                "{case}"
            );
        }
        assert_eq!(
            mark.place(&[day], session),
            Err(OffRoad::Changed),
            "the journey is gone"
        );
    }

    fn event_with(kind: Kind) -> Event {
        let mut event = journey("t-day", None);
        event.kind = kind;
        event
    }

    fn table(key: &str, heading: &str, per: Per) -> Table {
        Table {
            key: key.into(),
            dice: "1d20".into(),
            path: "Road.md".into(),
            heading: Some(heading.into()),
            per,
            problem: None,
            rows: vec![
                RollRow {
                    min: 1,
                    max: 14,
                    text: "Nothing stirs.".into(),
                },
                RollRow {
                    min: 15,
                    max: 20,
                    text: "Wolf Pack pick up the trail.".into(),
                },
            ],
            markup: vec![
                "Nothing stirs.".into(),
                "[[Wolf Pack]] pick up the trail.".into(),
            ],
        }
    }

    fn journey(id: &str, key: Option<&str>) -> Event {
        let mut event = Event::new(id.into(), Kind::Travel, None);
        event.checks_table = key.map(str::to_owned);
        event
    }

    #[test]
    fn t11_9_one_check_at_each_whole_interval_and_none_at_the_end() {
        assert_eq!(offsets("2 days", 24), Ok(vec![0, 24]));
        assert_eq!(offsets("2 days", 8), Ok(vec![0, 8, 16, 24, 32, 40]));
        assert_eq!(offsets("36 hours", 24), Ok(vec![0, 24]));
        for length in ["", "a while"] {
            assert_eq!(offsets(length, 24), Ok(vec![0]), "{length}");
        }
        assert_eq!(offsets("1 hour", 24), Ok(vec![0]));
        assert_eq!(offsets("0 days", 24), Ok(vec![]));
        assert_eq!(offsets("10 days", 1), Err(240));
        assert_eq!(name(Some(2 * DAY + 8 * HOUR), 24, &Per::Day), "Day 4");
        assert_eq!(
            name(Some(2 * DAY + 8 * HOUR), 8, &Per::Watch),
            "Day 3, 16:00"
        );
        assert_eq!(name(None, 24, &Per::Day), "Day 2");
        assert_eq!(
            span(Some(2 * DAY + 8 * HOUR), "2 days").as_deref(),
            Some("Day 3, 08:00 to Day 5, 08:00")
        );
    }

    #[test]
    fn t11_9_a_length_typed_over_a_newer_one_from_disk_waits_for_a_choice() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let id = book.add(Kind::Travel, None);
        book.save();
        let journey = book.events()[0].clone();
        book.length.type_words(&journey, "2 days");
        assert!(book.length.pending(&id));
        assert_eq!(book.length.words(&journey), "2 days");
        book.events_mut()[0].duration = "3 days".into();
        commit_length(&mut book, &id);
        assert_eq!(book.length, LengthDraft::default());
        assert!(book.conflict() && book.events()[0].duration == "2 days");
        let mut typed = LengthDraft::default();
        typed.type_words(&book.events()[0], "4 days");
        book.events_mut()[0].checks_table = Some("road".into());
        book.length = typed.clone();
        settle_length(&mut book, Some(0));
        assert_eq!(book.length, typed);
        book.events_mut()[0].checks_table = None;
        settle_length(&mut book, Some(0));
        assert_eq!(book.length, LengthDraft::default());
        assert_eq!(book.events()[0].duration, "4 days");
    }

    #[test]
    fn t11_9_the_table_menu_and_its_dice_words() {
        let tables = [table("road", "On the road", Per::Day)];
        let event = journey("journey", Some("road"));
        let view = View {
            event: &event,
            start: None,
            length: "",
            tables: &tables,
            planned: &|_| None,
            reveal: None,
        };
        assert_eq!(
            table_words(&view),
            ("On the road".to_owned(), Some("1d20 each day".to_owned()))
        );
        let mut other = table("ice", "On the road", Per::Day);
        other.path = "Ice.md".into();
        let duplicates = [
            tables[0].clone(),
            table("dusk", "On the road", Per::Day),
            other,
        ];
        assert_eq!(
            table_labels(&duplicates),
            [
                "On the road · Road.md · road",
                "On the road · Road.md · dusk",
                "On the road · Ice.md"
            ]
        );
        let event = journey("journey", Some("gone"));
        let view = View {
            event: &event,
            ..view
        };
        assert_eq!(table_words(&view), ("Table not found".to_owned(), None));
    }

    #[test]
    fn t11_10_the_first_table_follows_the_four_cases_never_a_key_or_file_order() {
        let road = table("road", "On the road", Per::Day);
        let sea = table("sea", "At sea", Per::Watch);
        let alone = [road.clone()];
        let both = [road.clone(), sea.clone()];
        let earlier = [
            journey("a", Some("sea")),
            journey("b", Some("road")),
            journey("c", Some("")),
            journey("this", None),
        ];
        assert_eq!(first_table(&earlier, "this", &alone), "road");
        assert_eq!(first_table(&earlier, "this", &both), "road");
        let mut moved = earlier.clone();
        moved.swap(0, 1);
        assert_eq!(first_table(&moved, "this", &both), "sea");
        assert_eq!(first_table(&earlier[2..], "this", &both), "");
        assert_eq!(
            first_table(&earlier, "this", &[sea, table("x", "X", Per::Day)]),
            ""
        );
    }

    #[test]
    fn t11_9_acts_keep_results_through_a_new_length_and_undo_their_own_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let id = book.add(Kind::Travel, None);
        let other = book.add(Kind::Travel, None);
        book.events_mut()[0].duration = "3 days".into();
        let tables = [table("road", "On the road", Per::Day)];
        let result = |book: &Book| result_line(book, &id).unwrap().0;
        let ticket = |book: &Book| result(book).press_undo().unwrap().ticket.unwrap();
        assert!(apply(&mut book, &id, &Act::Start, &tables).unwrap());
        let started = ticket(&book);
        assert_eq!(
            result(&book).words,
            "Encounter checks added to this journey."
        );
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("road"));
        let road = OnTable::of(&book.events()[0]);
        let batch = Act::Roll(road.clone(), State::default().batch(&[0, 24]).unwrap());
        let third = |value| Act::Roll(road.clone(), Roll::One(48, Some(value)));
        assert!(
            apply(&mut book, &id, &batch, &tables).is_err(),
            "a stale Roll all missed day three"
        );
        let journey = book.events()[0].clone();
        book.length.type_words(&journey, "2 days");
        assert!(
            apply(&mut book, &id, &third(16), &tables).is_err(),
            "day three is outside the draft"
        );
        crate::hermetic::closed::repeatable_uuids(5);
        assert!(apply(&mut book, &id, &batch, &tables).unwrap());
        let rolled = ticket(&book);
        assert!(
            apply(&mut book, &id, &batch, &tables).is_err(),
            "a second press cannot duplicate rolls"
        );
        book.length.type_words(&journey, "3 days");
        commit_length(&mut book, &id);
        assert_eq!(result(&book).words, "2 travel checks rolled.");
        assert_ne!(started, rolled, "a later act ends the earlier Undo");
        book.undo(&started);
        assert_eq!(
            book.events()[0].checks.len(),
            2,
            "an old press changes nothing"
        );
        assert_eq!(ticket(&book), rolled, "the roll still has its Undo");
        let saved = std::fs::read_to_string(dir.path().join(super::super::FILE)).unwrap();
        assert!(saved.contains("  - Check at 24h: \""), "{saved}");
        let typed = apply(&mut book, &id, &third(25), &tables);
        assert_eq!(typed, Err("1d20 rolled 25, and no row has it.".to_owned()));
        assert!(apply(&mut book, &id, &third(16), &tables).unwrap());
        let entered = ticket(&book);
        assert_eq!(
            book.events()[0].checks[2].words,
            "16 · [[Wolf Pack]] pick up the trail."
        );
        apply(&mut book, &other, &Act::Start, &tables).unwrap();
        let roll = Act::Roll(road.clone(), Roll::One(0, None));
        assert!(apply(&mut book, &other, &roll, &tables).is_err());
        assert!(book.events()[1].checks.is_empty());
        assert_eq!(ticket(&book), entered);
        book.undo(&entered);
        assert_eq!(book.events()[0].checks.len(), 2);
        assert_eq!(book.events()[1].checks_table.as_deref(), Some("road"));
        book.events_mut()[0].duration = "1 day".into();
        book.touch();
        book.save();
        book.reload();
        assert_eq!(
            (
                book.events()[0].duration.as_str(),
                book.events()[0].checks.len()
            ),
            ("1 day", 2)
        );
        assert_eq!(offsets("1 day", 24), Ok(vec![0]));
        let refused = apply(&mut book, &id, &Act::Choose(None), &tables);
        assert_eq!(refused, Err("Clear the results first.".to_owned()));
        for check in book.events()[0].checks.clone() {
            assert!(
                apply(
                    &mut book,
                    &id,
                    &Act::Clear(check.label, check.words),
                    &tables,
                )
                .unwrap()
            );
            let cleared = result(&book);
            assert_eq!(
                (
                    cleared.words.as_str(),
                    cleared.undo.unwrap().label.starts_with("Undo clear ")
                ),
                ("Check cleared.", true)
            );
        }
        let cleared = ticket(&book);
        assert!(!apply(&mut book, &id, &Act::Choose(Some("road".into())), &tables).unwrap());
        assert_eq!(ticket(&book), cleared, "choosing the same table keeps Undo");
        let path = dir.path().join(super::super::FILE);
        let before = std::fs::read(&path).unwrap();
        assert!(apply(&mut book, &id, &Act::Choose(None), &tables).unwrap());
        assert!(!shown(&book.events()[0]));
        assert!(offered(&book.events()[0], &tables) && !offered(&book.events()[0], &[]));
        let disabled = ticket(&book);
        book.undo(&disabled);
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("road"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(result_line(&book, &id).is_none());
        let tables = [table("sea", "At sea", Per::Day)];
        assert!(apply(&mut book, &id, &Act::Choose(Some("sea".into())), &tables).unwrap());
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("sea"));
        let choice = ticket(&book);
        let mut field = State::default();
        field.follow(road.clone());
        field.set_typed(&road, 0, "16");
        let stale = field.enter(&road, 0).unwrap();
        assert!(apply(&mut book, &id, &stale, &tables).is_err());
        assert_eq!(ticket(&book), choice);
        let sea = OnTable::of(&book.events()[0]);
        field.follow(sea.clone());
        assert!(field.typed(0).is_empty());
        field.set_typed(&sea, 0, "8");
        field.set_typed(&road, 0, "4");
        assert!(field.enter(&road, 0).is_none());
        field.submitted(&road, 0);
        assert_eq!(field.typed(0), "8");
        let mut outside = Book::default();
        outside.open(Some(dir.path()));
        outside.edit_event(&id, |event| event.notes = "Outside edit".into());
        outside.save();
        let changed = std::fs::read(&path).unwrap();
        assert_ne!(changed, before);
        book.undo(&choice);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            changed,
            "a changed event stops Undo"
        );
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("sea"));
        assert!(book.checks_done(&id).unwrap().refusal().is_some());
    }
}
