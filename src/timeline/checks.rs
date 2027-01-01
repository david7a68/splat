//! The encounter checks of a journey: its table, its rolls, and a fight that one of them gives.
use super::{Book, Check, Event, HOUR, Kind, Moment, Within, covers, read_duration};
use crate::design;
use crate::roll_table::{Per, Table};
use splat::dice::Random;
use splat_campaign::loot::Tables;
use std::collections::{BTreeMap, HashMap};

const MOST_CHECKS: usize = 31;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Start,
    Choose(Option<String>),
    /// Roll these checks. A typed number stands for its roll.
    Roll(Vec<(u64, Option<i64>)>),
    Clear(Check),
    Plan(Planned),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub name: String,
    pub picked: Option<Picked>,
    pub check: Check,
    pub session: Option<uuid::Uuid>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub group: bool,
    pub file: crate::encounters::AddFile,
}

impl Planned {
    pub fn target(&self) -> &str {
        self.picked
            .as_ref()
            .map_or(self.name.as_str(), |picked| picked.file.path.as_ref())
    }
}

#[derive(Debug, PartialEq)]
pub enum Offer {
    One(bool),
    Choose(Vec<(Picked, bool)>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoadMark {
    journey: String,
    at: u64,
    sum: String,
}

pub const ROAD_CHANGED: &str = "Its travel check changed, so this fight follows the last event.";
const ROAD_MARK: &str = "<!-- splat:check ";

pub fn marked(line: &str) -> (String, Option<RoadMark>) {
    let whole = line
        .split_once(ROAD_MARK)
        .and_then(|(before, rest)| Some((before, rest.split_once("-->")?)));
    let Some((before, (inner, after))) = whole else {
        return (line.to_owned(), None);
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
    (format!("{before}{after}"), mark)
}

pub fn without_marks(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| marked(line).0)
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

    fn checked_journey(
        &self,
        book: &Book,
        session: Option<uuid::Uuid>,
    ) -> Result<usize, &'static str> {
        let changed = || {
            if book.shape().of_session(session).is_empty() {
                "Its travel check changed."
            } else {
                ROAD_CHANGED
            }
        };
        let at = book.position(&self.journey).ok_or_else(changed)?;
        let journey = &book.events()[at];
        if journey.kind != Kind::Travel {
            return Err(changed());
        }
        if !journey.is_in(session) {
            return Err(if book.shape().of_session(session).is_empty() {
                "Its journey is in an earlier session."
            } else {
                "Its journey is in an earlier session, so this fight follows the last event."
            });
        }
        let same = |check: &Check| check.at == Some(self.at) && words_sum(&check.words) == self.sum;
        if !covers(journey, self.at) || !journey.checks.iter().any(same) {
            return Err(changed());
        }
        Ok(at)
    }

    /// The fight's place inside its journey, or why it follows the last event.
    pub fn place(&self, book: &Book, session: Option<uuid::Uuid>) -> Result<Within, &'static str> {
        self.checked_journey(book, session)?;
        Ok(Within {
            journey: self.journey.clone(),
            at: self.at,
        })
    }

    pub fn day_words(&self, book: &Book, session: Option<uuid::Uuid>) -> Option<String> {
        let at = self.checked_journey(book, session).ok()?;
        super::road_words(book.events(), &book.shape().starts, at, self.at * HOUR)
    }

    /// A result can still be planned after the journey was shortened.
    pub fn plan_source(&self, book: &Book, index: usize, tables: &Tables) -> String {
        let per = interval(&book.events()[index], tables);
        let when = name(book.shape().times[index], self.at, per);
        source(book, index, Some(when))
    }
}

fn words_sum(words: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(words.as_bytes()))[..16].to_owned()
}

pub fn shown(event: &Event) -> bool {
    event.kind == Kind::Travel && (event.checks_table.is_some() || !event.checks.is_empty())
}

pub fn offered(event: &Event, tables: &Tables) -> bool {
    event.kind == Kind::Travel && !shown(event) && !tables.is_empty()
}

/// The table for new checks: the only one, else the one that the last journey used.
fn first_table(events: &[Event], id: &str, tables: &Tables) -> String {
    if tables.len() == 1 {
        return tables[0].key.clone();
    }
    let journeys = events.iter().rev();
    let last = journeys
        .filter(|event| event.id != id && event.kind == Kind::Travel)
        .find_map(|event| event.checks_table.as_ref().filter(|key| !key.is_empty()));
    let known = |key: &&String| tables.table(key).is_some();
    last.filter(known).cloned().unwrap_or_default()
}

pub fn saved_key(event: &Event) -> Option<&str> {
    event.checks_table.as_deref().filter(|key| !key.is_empty())
}

fn chosen<'a>(event: &Event, tables: &'a Tables) -> Option<&'a Table> {
    tables.table(saved_key(event)?)
}

// A missing table gives no interval. Keep the ordinary daily labels then.
fn interval<'a>(event: &Event, tables: &'a Tables) -> &'a Per {
    chosen(event, tables).map_or(&Per::Day, |table| &table.per)
}

fn unavailable(event: &Event) -> String {
    match saved_key(event) {
        Some(key) => format!(
            "Restore the table with key “{key}” in World or choose another table for new rolls."
        ),
        _ => "Choose a table first.".into(),
    }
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

/// Use the same clock for the check's label and its date in a Timeline search.
pub fn moment(start: Option<Moment>, at: u64) -> Option<Moment> {
    Some(start?.after(at * HOUR))
}

fn name(start: Option<Moment>, at: u64, per: &Per) -> String {
    let Some(moment) = moment(start, at) else {
        return super::journey_elapsed(at);
    };
    match per {
        // Earlier rolls can fall between the days of the current table.
        Per::Day | Per::NotRead(_) if at.is_multiple_of(Per::Day.hours()) => {
            format!("Day {}", super::day_number(Some(moment.minute())))
        }
        _ => moment.words(),
    }
}

fn saved_name(start: Option<Moment>, check: &Check, per: &Per) -> String {
    match check.at {
        Some(at) => name(start, at, per),
        None => check.label.clone(),
    }
}

/// Two journeys can have the same name and start at the same time.
fn source(book: &Book, index: usize, check: Option<String>) -> String {
    let event = &book.events()[index];
    let journey = format!("{} (event {})", event.label(0), index + 1);
    match check.or_else(|| book.shape().times[index].map(Moment::words)) {
        Some(when) => format!("{when} · {journey}"),
        None => journey,
    }
}

fn waiting(event: &Event, schedule: &[u64]) -> Vec<u64> {
    let rolled = |at: &u64| event.checks.iter().any(|check| check.at == Some(*at));
    let open = schedule.iter().copied().filter(|at| !rolled(at));
    open.collect()
}

pub fn apply(book: &mut Book, id: &str, act: &Act, tables: &Tables) -> Result<bool, String> {
    let index = book
        .position(id)
        .ok_or("This journey is gone from the Timeline.")?;
    let event = &book.events()[index];
    if event.kind != Kind::Travel {
        return Err("This event is no longer a journey.".into());
    }
    let mut table = event.checks_table.clone();
    let mut rolls = event.checks.clone();
    let table_name = |key: &str| {
        let name = tables
            .table(key)
            .map_or_else(|| key.to_owned(), |table| table_label(tables, table));
        format!("“{name}”")
    };
    let current_table = |key: Option<&str>| match key {
        Some(key) if !key.is_empty() => format!(" · {}", table_name(key)),
        _ => String::new(),
    };
    let (words, label, check) = match act {
        Act::Start => {
            if !offered(event, tables) {
                return Ok(false);
            }
            table = Some(first_table(book.events(), id, tables));
            let which = current_table(table.as_deref());
            (
                format!("Encounter checks added{which}."),
                format!("checks{which}"),
                None,
            )
        }
        Act::Choose(Some(key)) => {
            table = Some(key.clone());
            let which = table_name(key);
            (
                format!("Changed the encounter table to {which}."),
                format!("change to table {which}"),
                None,
            )
        }
        Act::Choose(None) if !event.checks.is_empty() => {
            return Err("Clear the results first.".to_owned());
        }
        Act::Choose(None) => {
            table = None;
            let which = current_table(event.checks_table.as_deref());
            (
                format!("Removed encounter checks{which}."),
                format!("remove encounter checks{which}"),
                None,
            )
        }
        Act::Roll(wanted) => {
            let table = chosen(event, tables).ok_or_else(|| unavailable(event))?;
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
            let check = match wanted.as_slice() {
                [(at, _)] => Some(name(book.shape().times[index], *at, &table.per)),
                _ => None,
            };
            (format!("{rolled} rolled."), format!("roll {rolled}"), check)
        }
        Act::Clear(check) => {
            let at = rolls.iter().position(|roll| roll == check);
            rolls.remove(at.ok_or("That check changed on disk.")?);
            let per = interval(event, tables);
            let when = saved_name(book.shape().times[index], check, per);
            ("Check cleared.".into(), "clear check".into(), Some(when))
        }
        Act::Plan(_) => return Ok(false),
    };
    if event.checks_table == table && event.checks == rolls {
        return Ok(false);
    }
    let journey = source(book, index, check);
    let words = format!("{journey} · {words}");
    let label = format!("{label} · {journey}");
    book.change(index, words, label, |event| {
        event.checks_table = table;
        event.checks = rolls;
    });
    book.save();
    Ok(true)
}

pub struct View<'a> {
    pub event: &'a Event,
    pub start: Option<Moment>,
    pub tables: &'a Tables,
    /// Whether the plan has the result, by file when several match.
    pub planned: &'a dyn Fn(&str, &RoadMark) -> Option<Offer>,
}

#[derive(Default)]
struct Entry {
    words: String,
    warning: Option<String>,
}

/// The pending fields of one journey. Each field owns its reason for refusing a roll.
#[derive(Default)]
pub struct State {
    table: Option<String>,
    entries: BTreeMap<u64, Entry>,
    /// A refusal about the whole block, such as a table change.
    pub problem: Option<String>,
    reveal: Option<u64>,
}

impl State {
    pub fn follow(&mut self, journey: &Event) {
        if self.table != journey.checks_table {
            *self = Self {
                table: journey.checks_table.clone(),
                ..Default::default()
            };
        }
        // A saved check takes the place of its input, even after Redo or a disk edit.
        for at in journey.checks.iter().filter_map(|check| check.at) {
            self.entries.remove(&at);
        }
    }

    /// Both hosts apply the same outcome, including when removing a table hides the block.
    pub fn accepted(&mut self, act: &Act, result: Result<(), String>) -> bool {
        self.problem = None;
        self.reveal = None;
        if let Err(error) = result {
            if let Act::Roll(rolls) = act
                && let [(at, _)] = rolls[..]
            {
                self.refuse(at, error);
            } else {
                self.problem = Some(error);
            }
            return false;
        }
        match act {
            Act::Choose(None) => *self = Self::default(),
            Act::Roll(rolls) => {
                for (at, _) in rolls {
                    self.entries.remove(at);
                }
            }
            _ => {}
        }
        true
    }

    fn refuse(&mut self, at: u64, words: String) {
        self.entries.entry(at).or_default().warning = Some(words);
        self.reveal = Some(at);
    }

    pub fn take_reveal(&mut self) -> Option<u64> {
        self.reveal.take()
    }

    pub fn warning(&self, at: u64) -> Option<&str> {
        self.entries.get(&at)?.warning.as_deref()
    }

    pub fn typed(&self, at: u64) -> &str {
        self.entries.get(&at).map_or("", |entry| &entry.words)
    }

    pub fn set_typed(&mut self, at: u64, words: &str) {
        self.entries.remove(&at);
        if !words.is_empty() {
            self.entries.entry(at).or_default().words = words.to_owned();
        }
    }

    pub fn roll(&mut self, at: u64) -> Option<Act> {
        let typed = self.typed(at).trim();
        let value = design::parse_signed(typed);
        if value.is_none() && !typed.is_empty() {
            self.refuse(at, "Type a whole number.".into());
            return None;
        }
        Some(Act::Roll(vec![(at, value)]))
    }

    pub fn empty(&self, waiting: &[u64]) -> Vec<(u64, Option<i64>)> {
        let empty = |at: &&u64| self.typed(**at).trim().is_empty();
        let empty = waiting.iter().filter(empty);
        empty.map(|at| (*at, None)).collect()
    }
}

pub struct Block<'a> {
    pub table: Option<&'a Table>,
    pub rows: Vec<(String, Option<&'a Check>, u64)>,
    /// Results at hours that the journey no longer has.
    pub outside: Vec<(String, &'a Check)>,
    pub blocked: Option<String>,
    pub too_many: Option<usize>,
    pub waiting: Vec<u64>,
}

pub fn block<'a>(view: &View<'a>) -> Block<'a> {
    let table = chosen(view.event, view.tables);
    let per = interval(view.event, view.tables);
    let every = per.hours();
    let length = read_duration(view.event.duration.trim());
    let blocked = match table {
        None => Some(unavailable(view.event)),
        Some(table) if table.problem.is_some() => Some("Cannot roll".into()),
        Some(_) => None,
    };
    let named = |at: u64| match length {
        None if at == 0 => "This journey".to_owned(),
        _ => name(view.start, at, per),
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
        let label = saved_name(view.start, check, per);
        match check.at {
            Some(at) if fits(at) => rows.push((label, Some(check), at)),
            _ => outside.push((label, check)),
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

/// The name of each table, with its file and its key where two have one name.
pub fn table_labels<'a>(tables: impl IntoIterator<Item = &'a Table> + Clone) -> Vec<String> {
    let mut names = HashMap::new();
    for table in tables.clone() {
        *names.entry(table.name()).or_insert(0) += 1;
    }
    let label = |table: &Table| match table.name() {
        name if names[name] == 1 => name.to_owned(),
        name => format!("{name} · {}", table.source()),
    };
    tables.into_iter().map(label).collect()
}

fn table_label(tables: &Tables, table: &Table) -> String {
    let choice = tables.choices().get(&table.key).expect("a known table");
    match choice.detail {
        Some(splat_content::matching::choices::ChoiceDetail::File(source)) => {
            format!("{} · {source}", choice.words)
        }
        _ => choice.words,
    }
}

pub fn table_words(view: &View<'_>) -> (String, Option<String>) {
    if let Some(table) = chosen(view.event, view.tables) {
        let label = table_label(view.tables, table);
        let dice = format!("{} {}", table.dice, table.per.words());
        return (label, Some(dice));
    }
    let word = match saved_key(view.event) {
        None if !shown(view.event) => "No checks",
        Some(_) => "Table not found",
        _ => "Choose a table",
    };
    (word.to_owned(), None)
}

/// The encounters that a result names, and whether the plan has each.
pub fn offers(check: &Check, view: &View<'_>) -> Vec<(String, Offer)> {
    let Some(mark) = RoadMark::new(&view.event.id, check) else {
        return Vec::new();
    };
    let names = crate::sessions::linked_names(&check.words).into_iter();
    let known =
        names.filter_map(|name| (view.planned)(&name, &mark).map(|planned| (name, planned)));
    known.collect()
}

pub fn span(start: Option<Moment>, length: &str) -> Option<String> {
    let start = start?;
    let end = start.after(read_duration(length.trim()).filter(|minutes| *minutes > 0)?);
    Some(format!("{} to {}", start.words(), end.words()))
}

#[cfg(test)]
mod tests {
    use super::super::DAY;
    use super::*;
    use crate::roll_table::RollRow;

    fn table(key: &str, heading: &str, per: Per) -> Table {
        let row = |min, max, text: &str| RollRow {
            min,
            max,
            text: text.into(),
        };
        Table {
            key: key.into(),
            dice: "1d20".into(),
            path: "Road.md".into(),
            heading: Some(heading.into()),
            per,
            problem: None,
            rows: vec![
                row(1, 14, "Nothing stirs."),
                row(15, 20, "Wolf Pack waits."),
            ],
            markup: vec!["Nothing stirs.".into(), "[[Wolf Pack]] waits.".into()],
        }
    }

    fn journey(id: &str, key: Option<&str>) -> Event {
        let mut event = Event::new(id.into(), Kind::Travel, None);
        event.checks_table = key.map(str::to_owned);
        event
    }

    #[test]
    fn a_road_mark_places_the_fight_only_at_the_check_it_read() {
        let session = Some(uuid::Uuid::from_u128(1));
        let mut road = journey("t-road", Some("road"));
        road.session = session;
        road.duration = "2 days".into();
        road.checks = vec![Check::new(24, "16 · [[Wolf Pack]] waits.".into())];
        let mark = RoadMark::new("t-road", &road.checks[0]).unwrap();
        let line = format!("- [[Wolf Pack]] {}", mark.comment());
        for (line, words, read) in [
            (line.clone(), "- [[Wolf Pack]] ", Some(&mark)),
            (
                format!("{line} Bring silver."),
                "- [[Wolf Pack]]  Bring silver.",
                Some(&mark),
            ),
            ("- [[Wolf Pack]]".into(), "- [[Wolf Pack]]", None),
            ("- A <!-- splat:check at=x -->".into(), "- A ", None),
            (
                "- A <!-- splat:check at=2".into(),
                "- A <!-- splat:check at=2",
                None,
            ),
        ] {
            let found = marked(&line);
            assert_eq!((found.0.as_str(), found.1.as_ref()), (words, read));
        }
        let mut day = journey("t-day", None);
        day.kind = Kind::Day;
        let mut book = Book::default();
        book.events_mut().push(road.clone());
        let before = mark.day_words(&book, session);
        assert_eq!(before.as_deref(), Some("After 24 hours · Travel"));
        book.events_mut().insert(0, day);
        let words = mark.day_words(&book, session);
        assert_eq!(words.as_deref(), Some("Day 2 · Travel"));
        for (at, expected) in [(8, "Day 1, 08:00 · Travel"), (16, "Day 1, 16:00 · Travel")] {
            let check = Check::new(at, road.checks[0].words.clone());
            let watch = RoadMark::new("t-road", &check).unwrap();
            book.events_mut()[1].checks.push(check);
            assert_eq!(watch.day_words(&book, session).as_deref(), Some(expected));
        }
        let changes: [fn(&mut Event); 5] = [
            |road| road.checks[0].words = "16 · Another roll.".into(),
            |road| road.checks.clear(),
            |road| road.duration = "1 day".into(),
            |road| road.session = None,
            |road| road.id = "t-other".into(),
        ];
        for change in changes {
            let mut changed = road.clone();
            change(&mut changed);
            book.events_mut()[1] = changed;
            assert!(mark.place(&book, session).is_err());
            assert_eq!(mark.day_words(&book, session), None);
        }
    }

    #[test]
    fn a_journey_has_a_check_at_each_whole_interval() {
        for (length, every, checks) in [
            ("2 days", 24, Ok(vec![0, 24])),
            ("2d and 1 min", 24, Ok(vec![0, 24, 48])),
            ("2 days", 8, Ok(vec![0, 8, 16, 24, 32, 40])),
            ("36 hours", 24, Ok(vec![0, 24])),
            ("a while", 24, Ok(vec![0])),
            ("0 days", 24, Ok(vec![])),
            ("10 days", 1, Err(240)),
        ] {
            assert_eq!(offsets(length, every), checks, "{length}");
        }
        let mut road = journey("t-road", Some("road"));
        road.duration = "2 days".into();
        let day = Event::new("t-day".into(), Kind::Day, None);
        let events = [day, road];
        let checks = |events: &[Event]| {
            let start = super::super::moments(events).last().unwrap().0;
            let watch = |at| name(start, at, &Per::Watch);
            [watch(0), watch(8)]
        };
        assert_eq!(checks(&events[1..]), ["At departure", "After 8 hours"]);
        assert_eq!(checks(&events), ["Day 1", "Day 1, 08:00"]);
        let start = Some(Moment::At(2 * DAY + 8 * HOUR));
        assert_eq!(name(start, 24, &Per::Day), "Day 4");
        assert_eq!(name(start, 8, &Per::Watch), "Day 3, 16:00");
        assert_eq!(name(start, 16, &Per::Day), "Day 4, 00:00");
        let span = span(start, "2 days");
        assert_eq!(span.as_deref(), Some("Day 3, 08:00 to Day 5, 08:00"));
    }

    #[test]
    fn a_new_journey_takes_the_table_of_the_last_one() {
        let (road, sea) = (
            table("road", "Road", Per::Day),
            table("sea", "Sea", Per::Watch),
        );
        let earlier = [Some("sea"), Some("road"), Some(""), None].map(|key| journey("t", key));
        for (events, tables, first) in [
            (&earlier[..], vec![road.clone()], "road"),
            (&earlier[..], vec![road.clone(), sea.clone()], "road"),
            (&earlier[..1], vec![road.clone(), sea.clone()], "sea"),
            (&earlier[2..], vec![road.clone(), sea.clone()], ""),
            (
                &earlier[..],
                vec![sea.clone(), table("x", "X", Per::Day)],
                "",
            ),
        ] {
            assert_eq!(
                first_table(events, "this", &tables.into_iter().collect()),
                first
            );
        }
        let mut ice = table("ice", "Road", Per::Day);
        ice.path = "Ice.md".into();
        let labels = table_labels(&[road, sea, ice]);
        assert_eq!(
            labels,
            ["Road · Road.md · road", "Sea", "Road · Ice.md · ice"]
        );
    }

    #[test]
    fn chosen_table_follows_its_key_and_keeps_earlier_names() {
        use splat_campaign::roll_table::TABLE_NAMES;
        let ice = "## Road\n\n<!-- splat:rolls key=ice dice=1d6 -->\n\n| d6 | Sight |\n| --- | --- |\n| 1-6 | Snow. |\n";
        let road = ice.replace("key=ice", "key=road");
        let event = journey("t-road", Some("ice"));
        let current = |tables: &Tables| {
            table_words(&View {
                event: &event,
                start: None,
                tables,
                planned: &|_, _| None,
            })
            .0
        };
        let original =
            Tables::in_campaign([("Ice.md", ice), ("South.md", ice), ("Road.md", &road)]);
        assert_eq!(current(&original), "Road · Ice.md · ice");
        let mut later = original.clone();
        let wind = ice.replace("Snow.", "Wind.");
        let river = ice.replace("## Road", "## River");
        later.replace("Ice.md", ice, &wind);
        later.replace("South.md", ice, &river);
        let names = TABLE_NAMES.get();
        assert_eq!(current(&later), "Road · Ice.md · ice");
        assert_eq!(
            TABLE_NAMES.get(),
            names,
            "same choices after a cell edit or a hidden heading"
        );
        later.replace("Ice.md", &wind, &river);
        assert_eq!(current(&later), "River");
        later.replace("Road.md", &road, &road.replace("Road", "River"));
        assert_eq!(current(&later), "River · Ice.md · ice");
        later.replace("Ice.md", &river, "");
        assert_eq!(current(&later), "River · South.md · ice");
        later.replace("East.md", "", ice);
        assert_eq!(current(&later), "Road");
        later.replace("East.md", ice, "");
        assert_eq!(current(&later), "River · South.md · ice");
        later.replace("South.md", &river, "");
        assert_eq!(current(&later), "Table not found");
        assert_eq!(current(&original), "Road · Ice.md · ice");
    }

    #[test]
    fn saved_watches_keep_their_time_when_the_table_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        book.add(Kind::Day, None);
        let tables = [
            table("sea", "Sea", Per::Watch),
            table("road", "Road", Per::Day),
        ]
        .into_iter()
        .collect();
        let [out, back] = ["Outward", "Homeward"].map(|title| {
            let id = book.add(Kind::Travel, None);
            book.edit_event(&id, |event| {
                event.title = title.into();
                event.duration = "1 day".into();
                event.checks_table = Some("sea".into());
            });
            id
        });
        let all = Act::Roll(vec![(0, Some(1)), (8, Some(2)), (16, Some(3))]);
        assert_eq!(apply(&mut book, &out, &all, &tables), Ok(true));
        let labels = |book: &Book, daily: bool| {
            let view = View {
                event: &book.events()[1],
                start: book.shape().times[1],
                tables: &tables,
                planned: &|_, _| None,
            };
            let block = block(&view);
            assert_eq!(block.outside.len(), if daily { 2 } else { 0 });
            let rows = block
                .rows
                .iter()
                .map(|(label, check, _)| (label.as_str(), check.unwrap().at));
            let outside = block
                .outside
                .iter()
                .map(|(label, check)| (label.as_str(), check.at));
            assert_eq!(
                rows.chain(outside).collect::<Vec<_>>(),
                [
                    ("Day 1", Some(0)),
                    ("Day 1, 08:00", Some(8)),
                    ("Day 1, 16:00", Some(16)),
                ]
            );
        };
        labels(&book, false);
        let daily = Act::Choose(Some("road".into()));
        for (id, source) in [
            (&out, "Day 1 · Outward (event 2)"),
            (&back, "Day 2, 00:00 · Homeward (event 3)"),
        ] {
            assert_eq!(apply(&mut book, id, &daily, &tables), Ok(true));
            let act = book.acts.of(id).unwrap();
            assert_eq!(
                act.words,
                format!("{source} · Changed the encounter table to “Road”.")
            );
            assert_eq!(
                act.undo.as_ref().unwrap(),
                &format!("Undo change to table “Road” · {source}")
            );
        }
        labels(&book, true);
        let change = book.acts.of(&out).unwrap().id;
        let check = book.events()[1].checks[1].clone();
        assert_eq!(
            apply(&mut book, &out, &Act::Clear(check), &tables),
            Ok(true)
        );
        let clear = book.acts.of(&out).unwrap();
        assert_eq!(
            clear.words,
            "Day 1, 08:00 · Outward (event 2) · Check cleared."
        );
        assert_eq!(
            clear.undo.as_deref(),
            Some("Undo clear check · Day 1, 08:00 · Outward (event 2)")
        );
        assert!(book.undo(clear.id));
        labels(&book, true);
        assert!(book.undo(change));
        labels(&book, false);
        assert_eq!(book.events()[2].checks_table.as_deref(), Some("road"));
    }

    #[test]
    fn rolls_stay_through_a_change_of_length_and_each_act_has_an_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let id = book.add(Kind::Travel, None);
        book.edit_event(&id, |event| event.duration = "3 days".into());
        let tables = [table("road", "Road", Per::Day)].into_iter().collect();
        let act = |book: &mut Book, act| apply(book, &id, &act, &tables);
        let words = |book: &Book| book.acts.of(&id).unwrap().words.clone();
        let undo = |book: &mut Book| book.undo(book.acts.of(&id).unwrap().id);
        assert_eq!(act(&mut book, Act::Start), Ok(true));
        let mut state = State::default();
        state.follow(&book.events()[0]);
        state.set_typed(48, "x");
        assert!(state.roll(48).is_none() && state.warning(48).is_some());
        state.set_typed(0, "9");
        assert_eq!(
            state.warning(48),
            Some("Type a whole number."),
            "the refusal belongs to the last field"
        );
        state.set_typed(0, "");
        let two = Act::Roll(state.empty(&[0, 24, 48]));
        assert_eq!(act(&mut book, two.clone()), Ok(true));
        assert_eq!(words(&book), "Travel (event 1) · 2 travel checks rolled.");
        assert!(act(&mut book, two).is_err(), "a second press");
        state.set_typed(48, "25");
        let far = state.roll(48).unwrap();
        let none = act(&mut book, far);
        assert_eq!(none, Err("1d20 rolled 25, and no row has it.".into()));
        state.set_typed(48, "16");
        let third = state.roll(48).unwrap();
        assert_eq!(act(&mut book, third.clone()), Ok(true));
        assert_eq!(
            words(&book),
            "After 48 hours · Travel (event 1) · 1 travel check rolled."
        );
        let check = book.events()[0].checks[2].clone();
        assert_eq!(check.words, "16 · [[Wolf Pack]] waits.");
        assert!(undo(&mut book));
        assert_eq!(book.events()[0].checks.len(), 2);

        book.edit_event(&id, |event| event.duration = "1 day".into());
        book.save();
        book.reload();
        assert_eq!(book.events()[0].checks.len(), 2, "results stay");
        assert!(act(&mut book, third).is_err(), "outside the journey now");
        let planned = |name: &str, _: &RoadMark| (name == "Wolf Pack").then_some(Offer::One(false));
        let view = View {
            event: &book.events()[0],
            start: Some(Moment::Day(1)),
            tables: &tables,
            planned: &planned,
        };
        let block = block(&view);
        assert_eq!((block.rows.len(), block.outside.len()), (1, 1));
        assert_eq!(
            offers(&check, &view),
            [("Wolf Pack".to_owned(), Offer::One(false))]
        );
        let many = Check::new(0, "[[A]] [[B]] [[C]] [[D]] [[A]]".into());
        let all = View {
            planned: &|name, _| Some(Offer::One(name != "D")),
            ..view
        };
        let choices = offers(&many, &all);
        assert_eq!(choices.len(), 4);
        assert_eq!(choices[3], ("D".to_owned(), Offer::One(false)));
        let dice = Some("1d20 each day".to_owned());
        assert_eq!(table_words(&view), ("Road".to_owned(), dice));

        assert!(act(&mut book, Act::Choose(None)).is_err(), "it has results");
        for check in book.events()[0].checks.clone() {
            assert_eq!(act(&mut book, Act::Clear(check)), Ok(true));
        }
        state.set_typed(0, "16");
        state.follow(&book.events()[0]);
        assert_eq!(state.typed(0), "16");
        state.follow(&journey(&id, Some("sea")));
        assert_eq!(state.typed(0), "", "a number is for the dice of its table");
        assert_eq!(act(&mut book, Act::Choose(Some("road".into()))), Ok(false));
        assert_eq!(
            words(&book),
            "After 24 hours · Travel (event 1) · Check cleared.",
            "no change keeps the Undo"
        );
        assert_eq!(act(&mut book, Act::Choose(None)), Ok(true));
        assert!(!shown(&book.events()[0]) && offered(&book.events()[0], &tables));
        assert!(undo(&mut book) && shown(&book.events()[0]));
    }
}
