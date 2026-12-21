//! How a fight’s XP compares with the party’s XP budget.

use crate::design::memo::{Key, Measure, Memos, Revision};
use serde::Deserialize;
use serde_yaml_ng::Value;
use splat::content::Entry;
use std::collections::BTreeMap;

pub const CONTRACT: &str = "dnd2024:rules_combat_encounters_step_2_determine_your_xp_budget";

pub fn creature_xp(entry: &Entry) -> Option<u64> {
    crate::library::presentation::challenge_text(entry)
        .and_then(splat::content::stat_blocks::challenge_xp)
}

pub fn character_level(entry: &Entry) -> Option<Option<u64>> {
    let sheet = entry.fields.get("splat_character")?;
    Some(sheet.get("level").and_then(Value::as_u64))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Budgets(BTreeMap<u64, [u64; 3]>);

impl Budgets {
    pub fn of_rule(rule: &Value) -> Option<Self> {
        #[derive(Deserialize)]
        struct Row {
            level: u64,
            low: u64,
            moderate: u64,
            high: u64,
        }
        if rule.get("implementation")?.as_str()?.trim() != CONTRACT {
            return None;
        }
        let rows: Vec<Row> =
            serde_yaml_ng::from_value(rule.get("parameters")?.get("per_character_xp")?.clone())
                .ok()?;
        let table: BTreeMap<_, _> = rows
            .into_iter()
            .map(|row| (row.level, [row.low, row.moderate, row.high]))
            .collect();
        (!table.is_empty()).then_some(Self(table))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    pub budgets: Option<Budgets>,
    pub party: BTreeMap<uuid::Uuid, Option<u64>>,
    pub stated: Option<Stated>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Word {
    Low,
    Moderate,
    High,
    AboveHigh,
}

impl Word {
    pub fn text(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Moderate => "Moderate",
            Self::High => "High",
            Self::AboveHigh => "Above High",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Difficulty {
    pub xp: u64,
    pub rating: Option<Rating>,
    pub unknown: u64,
    pub missing: Option<Missing>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Missing {
    pub what: Unknown,
    pub at: Vec<usize>,
    pub names: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unknown {
    Xp,
    Level,
}

impl Missing {
    pub fn words(&self) -> Option<String> {
        self.named(false)
    }

    fn prefix(&self, after: bool) -> &'static str {
        match (after, self.what) {
            (true, Unknown::Xp) => "no XP for",
            (true, Unknown::Level) => "no level for",
            (false, Unknown::Xp) => "XP not known:",
            (false, Unknown::Level) => "Level not known:",
        }
    }

    fn named(&self, after: bool) -> Option<String> {
        let first = self.names.first()?;
        Some(match self.names.len() - 1 {
            0 => format!("{} {first}", self.prefix(after)),
            more => format!("{} {first} and {more} more", self.prefix(after)),
        })
    }

    pub fn fitted(&self, fits: impl Fn(&str) -> bool) -> Option<String> {
        self.fitted_in(false, fits)
    }

    fn fitted_in(&self, after: bool, fits: impl Fn(&str) -> bool) -> Option<String> {
        let whole = self.named(after)?;
        if fits(&whole) {
            return Some(whole);
        }
        let first = self.names.first()?;
        let more = match self.names.len() - 1 {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let letters: Vec<char> = first.chars().collect();
        let words = |kept: usize| {
            let name: String = letters[..kept].iter().collect();
            format!("{} {}…{more}", self.prefix(after), name.trim_end())
        };
        crate::design::fitting::first_fit(
            (1..letters.len()).rev(),
            |_| true,
            |kept| Some(words(kept)).filter(|words| fits(words)),
        )
        .map(|(_, words)| words)
        .or_else(|| Some(self.short().to_owned()))
    }

    pub fn unsaid<'a>(&self, members: impl IntoIterator<Item = (&'a Member, bool)>) -> Self {
        let members: Vec<(&Member, bool)> = members.into_iter().collect();
        let mut shown = members.iter().filter(|(_, shown)| *shown).peekable();
        let says_whose = self.what == Unknown::Xp
            && shown.peek().is_some()
            && shown.all(|(member, _)| member.no_xp);
        if !says_whose {
            return self.clone();
        }
        let mut names: Vec<String> = Vec::new();
        for (member, shown) in &members {
            if member.no_xp && !shown && !names.contains(&member.called) {
                names.push(member.called.clone());
            }
        }
        Self {
            names,
            ..self.clone()
        }
    }

    pub fn short(&self) -> &'static str {
        match self.what {
            Unknown::Xp => "XP not known",
            Unknown::Level => "Level not known",
        }
    }
}

impl Difficulty {
    pub fn parts(&self) -> Option<Vec<Part>> {
        match (&self.rating, &self.missing) {
            (Some(rating), _) => Some(rating.parts(true)),
            (None, Some(missing)) => Some(vec![(missing.short().to_owned(), false)]),
            (None, None) => None,
        }
    }

    pub fn form(&self) -> Option<String> {
        Some(self.parts()?.into_iter().map(|(words, _)| words).collect())
    }

    pub fn named(mut self, name: impl Fn(Unknown, usize) -> Option<String>) -> Self {
        if let Some(missing) = &mut self.missing {
            for at in &missing.at {
                if let Some(name) = name(missing.what, *at)
                    && !missing.names.contains(&name)
                {
                    missing.names.push(name);
                }
            }
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rating {
    pub word: Word,
    pub budgets: [u64; 3],
    pub xp: u64,
    pub characters: usize,
    pub levels: (u64, u64),
    pub party: Weighed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weighed {
    #[default]
    Roster,
    Campaign,
    Stated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Stated {
    pub count: u64,
    pub level: u64,
}

impl Scale {
    pub fn level(&self, character: &Entry) -> Option<Option<u64>> {
        character_level(character)?;
        Some(self.party.get(&character.id).copied().flatten())
    }

    pub fn weigh(
        &self,
        party: &[Option<u64>],
        foes: impl IntoIterator<Item = Option<u64>>,
    ) -> Difficulty {
        let (mut xp, mut unknown, mut any) = (0_u64, Vec::new(), false);
        for (at, foe) in foes.into_iter().enumerate() {
            any = true;
            match foe {
                Some(each) => xp = xp.saturating_add(each),
                None => unknown.push(at),
            }
        }
        let unknown_count = unknown.len() as u64;
        let (party, weighed) = self.weighed_party(party);
        let party = party.as_slice();
        let rating = (any && unknown.is_empty())
            .then(|| self.rate(party, xp, weighed))
            .flatten();
        let levels = || {
            (0..party.len())
                .filter(|at| party[*at].is_none())
                .collect::<Vec<_>>()
        };
        let missing = (any && rating.is_none() && !party.is_empty() && self.budgets.is_some())
            .then(|| match unknown.is_empty() {
                false => (Unknown::Xp, unknown),
                true => (Unknown::Level, levels()),
            })
            .filter(|(_, at)| !at.is_empty())
            .map(|(what, at)| Missing {
                what,
                at,
                names: Vec::new(),
            });
        Difficulty {
            xp,
            rating,
            unknown: unknown_count,
            missing,
        }
    }

    pub fn weighed_party(&self, roster: &[Option<u64>]) -> (Vec<Option<u64>>, Weighed) {
        if !roster.is_empty() {
            (roster.to_vec(), Weighed::Roster)
        } else if !self.party.is_empty() {
            (self.party.values().copied().collect(), Weighed::Campaign)
        } else if let Some(stated) = self.stated {
            let count = usize::try_from(stated.count).unwrap_or(0);
            (vec![Some(stated.level); count], Weighed::Stated)
        } else {
            (Vec::new(), Weighed::Campaign)
        }
    }

    fn rate(&self, party: &[Option<u64>], xp: u64, weighed: Weighed) -> Option<Rating> {
        if party.is_empty() {
            return None;
        }
        let table = &self.budgets.as_ref()?.0;
        let mut budgets = [0_u64; 3];
        let (mut low, mut high) = (u64::MAX, 0);
        for level in party {
            let level = (*level)?;
            for (sum, each) in budgets.iter_mut().zip(table.get(&level)?) {
                *sum = sum.saturating_add(*each);
            }
            (low, high) = (low.min(level), high.max(level));
        }
        let word = match budgets.iter().position(|budget| xp <= *budget) {
            Some(0) => Word::Low,
            Some(1) => Word::Moderate,
            Some(_) => Word::High,
            None => Word::AboveHigh,
        };
        Some(Rating {
            word,
            budgets,
            xp,
            characters: party.len(),
            levels: (low, high),
            party: weighed,
        })
    }
}

pub type Part = (String, bool);

pub fn xp_words(xp: u64) -> String {
    format!("XP {}", crate::encounter_run::grouped_number(xp))
}

impl Rating {
    pub fn parts(&self, limit: bool) -> Vec<Part> {
        let mut parts = vec![
            (format!("{} · ", xp_words(self.xp)), false),
            (self.word.text().to_owned(), true),
        ];
        if limit && self.word != Word::AboveHigh {
            parts.push((
                format!(
                    " (up to {})",
                    crate::encounter_run::grouped_number(self.budgets[self.word as usize])
                ),
                false,
            ));
        }
        parts
    }

    pub fn form(&self, limit: bool) -> String {
        self.parts(limit)
            .into_iter()
            .map(|(words, _)| words)
            .collect()
    }

    pub fn budget_line(&self) -> String {
        let who = match self.party {
            Weighed::Roster => self.characters.to_string(),
            Weighed::Campaign => format!("the party of {}", self.characters),
            Weighed::Stated => format!("a stated party of {}", self.characters),
        };
        let levels = match self.levels {
            (low, high) if low == high => format!("level {low}"),
            (low, high) => format!("levels {low} to {high}"),
        };
        let [low, moderate, high] = self.budgets.map(crate::encounter_run::grouped_number);
        format!("Budget for {who} at {levels}: Low {low} · Moderate {moderate} · High {high}")
    }
}

pub struct Line<'a> {
    difficulty: &'a Difficulty,
    units: Vec<Unit>,
    label: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Member {
    count: usize,
    name: String,
    called: String,
    no_xp: bool,
}

impl Member {
    pub fn new(count: usize, name: impl Into<String>, no_xp: bool) -> Self {
        let name = name.into();
        Self {
            count,
            called: name.clone(),
            name,
            no_xp,
        }
    }

    pub fn renamed(count: usize, shown: &str, base: &str, no_xp: bool) -> Self {
        Self {
            count,
            name: format!("{shown} (as {base})"),
            called: shown.to_owned(),
            no_xp,
        }
    }

    pub fn words(&self) -> String {
        format!(
            "{} × {}",
            crate::design::count(self.count, "", ""),
            self.name
        )
    }

    fn ledger_words(&self) -> String {
        counted_name(self.count, &self.name)
    }
}

pub fn counted_name(count: usize, name: &str) -> String {
    if count == 1 {
        name.to_owned()
    } else {
        format!("{} × {name}", crate::design::count(count, "", ""))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fact {
    Changed,
    #[cfg(any(test, feature = "test-support"))]
    Built(String),
}

impl Fact {
    pub fn words(&self) -> &str {
        match self {
            Self::Changed => "Changed",
            #[cfg(any(test, feature = "test-support"))]
            Self::Built(words) => words,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Summary {
    pub party: usize,
    pub members: Vec<Member>,
    pub facts: Vec<Fact>,
}

impl Summary {
    pub fn text(&self) -> String {
        self.formatted(Member::words)
    }

    pub fn ledger_text(&self) -> String {
        self.formatted(Member::ledger_words)
    }

    fn formatted(&self, words: fn(&Member) -> String) -> String {
        let mut parts = Vec::new();
        if self.party > 0 {
            parts.push(party_words(self.party));
        }
        if !self.members.is_empty() {
            let members: Vec<String> = self.members.iter().map(words).collect();
            parts.push(members.join(", "));
        }
        parts.extend(self.facts.iter().map(|fact| fact.words().to_owned()));
        parts.join(" · ")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_built(text: &str) -> Self {
        let (party, rest) = match text.split_once(" · ") {
            Some((first, rest)) => (first, rest),
            None => (text, ""),
        };
        let count = party
            .strip_suffix(" party")
            .filter(|count| !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()))
            .and_then(|count| count.parse().ok());
        let (party, rest) = match count {
            Some(count) => (count, rest),
            None => (0, text),
        };
        Self {
            party,
            members: Vec::new(),
            facts: (!rest.is_empty())
                .then(|| Fact::Built(rest.to_owned()))
                .into_iter()
                .collect(),
        }
    }
}

impl From<&Summary> for Summary {
    fn from(summary: &Summary) -> Self {
        summary.clone()
    }
}

fn party_words(party: usize) -> String {
    crate::design::count(party, "party", "party")
}

pub use splat_content_ui::roster::FightAfter;

const PARTY_GOES: usize = 0;
const LIMIT_GOES: usize = 1;
const MEMBERS_GO: usize = 2;
const SIDE_GOES: usize = 3;
const WORTH_GOES: usize = 4;
const NUMBER_GOES: usize = 10;
const SUMMARY_GOES: usize = 20;

struct Unit {
    before: &'static str,
    words: String,
    rank: usize,
    summary: bool,
    member: Option<Member>,
    opaque: bool,
}

impl Unit {
    fn fact(words: String, rank: usize) -> Self {
        Self {
            before: " · ",
            words,
            rank,
            summary: false,
            member: None,
            opaque: false,
        }
    }
}

struct Stage {
    gone_through: Option<usize>,
    cut: Option<(usize, String)>,
}

impl Stage {
    fn dropped(&self, rank: usize) -> bool {
        self.gone_through.is_some_and(|last| rank <= last)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fitted {
    pub lead: String,
    pub form: Vec<Part>,
    pub cut: bool,
    pub wrap: bool,
}

impl Fitted {
    pub fn text(&self) -> String {
        let form: String = self.form.iter().map(|(words, _)| words.as_str()).collect();
        match (self.lead.is_empty(), form.is_empty()) {
            (true, _) => form,
            (false, true) => self.lead.clone(),
            (false, false) => format!("{} · {form}", self.lead),
        }
    }
}

fn cut_at_words(text: &str, fits: &impl Fn(&str) -> bool) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let cut = |kept: usize| {
        let kept = words[..kept]
            .join(" ")
            .trim_end_matches(['·', ',', ' ', '…'])
            .to_owned();
        (!kept.is_empty()).then(|| format!("{kept}…"))
    };
    crate::design::fitting::first_fit(
        (1..words.len()).rev(),
        |_| true,
        |kept| cut(kept).filter(|cut| fits(cut)),
    )
    .map_or_else(|| "…".to_owned(), |(_, cut)| cut)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

fn count_work(built: usize, measured: usize) {
    #[cfg(any(test, feature = "test-support"))]
    WORK.with(|work| {
        let (b, m) = work.get();
        work.set((b + built, m + measured));
    });
    let _ = (built, measured);
}

impl<'a> Line<'a> {
    pub fn ledger(difficulty: &'a Difficulty, summary: impl Into<Summary>) -> Self {
        Self::build(difficulty, summary.into(), Member::ledger_words)
    }

    pub fn roster(difficulty: &'a Difficulty, summary: impl Into<Summary>) -> Self {
        Self::build(difficulty, summary.into(), Member::words)
    }

    fn build(difficulty: &'a Difficulty, summary: Summary, words: fn(&Member) -> String) -> Self {
        count_work(1, 0);
        let Summary {
            party,
            members,
            facts,
        } = summary;
        let mut units = Vec::new();
        if party > 0 {
            units.push(Unit::fact(party_words(party), PARTY_GOES));
        }
        let mut rank = SUMMARY_GOES + members.len() + facts.len();
        for (at, member) in members.into_iter().enumerate() {
            units.push(Unit {
                before: if at == 0 { " · " } else { ", " },
                words: words(&member),
                rank,
                summary: true,
                member: Some(member),
                opaque: false,
            });
            rank -= 1;
        }
        for fact in facts {
            units.push(Unit {
                summary: true,
                opaque: true,
                ..Unit::fact(fact.words().to_owned(), rank)
            });
            rank -= 1;
        }
        Self {
            difficulty,
            units,
            label: None,
        }
    }

    pub fn fight_after(difficulty: &'a Difficulty, parts: FightAfter<'a>) -> Self {
        count_work(1, 0);
        let worth = if difficulty.parts().is_some() {
            ""
        } else {
            parts.worth
        };
        Self {
            difficulty,
            units: [
                (parts.side, SIDE_GOES),
                (parts.members, MEMBERS_GO),
                (worth, WORTH_GOES),
            ]
            .into_iter()
            .filter(|(words, _)| !words.is_empty())
            .map(|(words, rank)| Unit::fact(words.to_owned(), rank))
            .collect(),
            label: Some("Fight after: "),
        }
    }

    fn stages(&self) -> Vec<Stage> {
        let mut ranked: Vec<_> = self
            .units
            .iter()
            .enumerate()
            .map(|(at, unit)| (unit.rank, Some(at)))
            .collect();
        if self.difficulty.rating.is_some() {
            ranked.extend([(LIMIT_GOES, None), (NUMBER_GOES, None)]);
        }
        ranked.sort_by_key(|(rank, _)| *rank);
        let mut stages = Vec::new();
        let mut gone_through = None;
        for (rank, at) in ranked {
            stages.push(Stage {
                gone_through,
                cut: None,
            });
            if let Some(at) = at
                && self.units[at].opaque
            {
                let words = &self.units[at].words;
                let mut ends: Vec<(usize, &str)> = words
                    .match_indices(", ")
                    .chain(words.match_indices(" · "))
                    .collect();
                ends.sort_by_key(|(end, _)| std::cmp::Reverse(*end));
                for (end, separator) in ends {
                    stages.push(Stage {
                        gone_through,
                        cut: Some((at, format!("{}{} …", &words[..end], separator.trim_end()))),
                    });
                }
            }
            gone_through = Some(rank);
        }
        stages.push(Stage {
            gone_through,
            cut: None,
        });
        stages
    }

    fn lead(&self, stage: &Stage) -> String {
        let mut text = String::new();
        let mut cut = false;
        for (at, unit) in self.units.iter().enumerate() {
            if stage.dropped(unit.rank) {
                if unit.summary && !cut {
                    cut = true;
                    if !text.is_empty() {
                        text.push_str(unit.before.trim_end());
                        text.push(' ');
                    }
                    text.push('…');
                }
                continue;
            }
            if !text.is_empty() {
                text.push_str(unit.before);
            }
            match &stage.cut {
                Some((shortened, words)) if *shortened == at => {
                    cut = true;
                    text.push_str(words);
                }
                _ => text.push_str(&unit.words),
            }
        }
        text
    }

    fn members<'s>(&'s self, stage: &'s Stage) -> impl Iterator<Item = (&'s Member, bool)> + 's {
        self.units.iter().filter_map(move |unit| {
            let member = unit.member.as_ref()?;
            Some((member, !stage.dropped(unit.rank)))
        })
    }

    fn with_label(&self, parts: Vec<Part>) -> Vec<Part> {
        self.label
            .map(|label| (label.to_owned(), false))
            .into_iter()
            .chain(parts)
            .collect()
    }

    pub fn shortest(&self) -> Option<Fitted> {
        let last = self.stages().pop()?;
        let lead = self.lead(&last);
        let form = match (&self.difficulty.rating, &self.difficulty.missing) {
            (Some(rating), _) => self.with_label(vec![(rating.word.text().to_owned(), true)]),
            (None, Some(missing)) => self.with_label(vec![(missing.short().to_owned(), false)]),
            (None, None) if self.label.is_some() => Vec::new(),
            (None, None) => return None,
        };
        Some(Fitted {
            lead,
            form,
            cut: last.gone_through.is_some(),
            wrap: false,
        })
    }

    pub fn fit_or_wrap(&self, fits: impl Fn(&str) -> bool) -> Option<Fitted> {
        if let Some(shortest) = self.shortest()
            && self.label.is_some()
            && !fits(&shortest.text())
        {
            count_work(0, 1);
            return Some(Fitted {
                wrap: true,
                cut: true,
                ..shortest
            });
        }
        self.fit(fits)
    }

    pub fn fit(&self, fits: impl Fn(&str) -> bool) -> Option<Fitted> {
        let fits = |text: &str| {
            count_work(0, 1);
            fits(text)
        };
        let stages = self.stages();
        let last = stages.last().expect("the stage after the last part drops");
        let line = |stage: &Stage, form: Vec<Part>, cut: bool| Fitted {
            lead: self.lead(stage),
            form,
            cut: cut || stage.gone_through.is_some() || stage.cut.is_some(),
            wrap: false,
        };
        let fallback = |fitted: Fitted| {
            if fits(&fitted.text()) {
                return fitted;
            }
            Fitted {
                lead: String::new(),
                form: vec![(cut_at_words(&fitted.text(), &fits), false)],
                cut: true,
                wrap: false,
            }
        };
        let rating = self.difficulty.rating.as_ref();
        let missing = self
            .difficulty
            .missing
            .as_ref()
            .filter(|_| rating.is_none());
        if rating.is_none() && missing.is_none() && self.label.is_none() {
            return None;
        }
        let reason = |words: String| self.with_label(vec![(words, false)]);
        let whole = |missing: &Missing, stage: &Stage| {
            missing
                .unsaid(self.members(stage))
                .named(self.label.is_some())
                .unwrap_or_else(|| missing.short().to_owned())
        };
        let form = |stage: &Stage| match (rating, missing) {
            (Some(rating), _) => self.with_label(if stage.dropped(NUMBER_GOES) {
                vec![(rating.word.text().to_owned(), true)]
            } else {
                rating.parts(!stage.dropped(LIMIT_GOES))
            }),
            (None, Some(missing)) => reason(whole(missing, stage)),
            (None, None) => Vec::new(),
        };
        for stage in &stages {
            let fitted = line(stage, form(stage), false);
            if fits(&fitted.text()) {
                return Some(fitted);
            }
        }
        let Some(missing) = missing else {
            return Some(fallback(line(last, form(last), true)));
        };
        let compose = |words: &str| line(last, reason(words.to_owned()), false).text();
        let words = missing
            .unsaid(self.members(last))
            .fitted_in(self.label.is_some(), |words| fits(&compose(words)))
            .unwrap_or_else(|| missing.short().to_owned());
        let cut = words != whole(missing, last);
        Some(fallback(line(last, reason(words), cut)))
    }
}

pub struct Kept<K, V: Sync = Option<Fitted>, C: Key = Revision> {
    fits: Memos<K, (C, Measure), V>,
    shortest: Memos<K, (C, Measure), f32>,
    widest: Memos<K, (C, Measure), Option<f32>>,
}

impl<K, V: Sync, C: Key> Default for Kept<K, V, C> {
    fn default() -> Self {
        Self {
            fits: Memos::default(),
            shortest: Memos::default(),
            widest: Memos::default(),
        }
    }
}

impl<K: std::hash::Hash + Eq + Clone, C: Key> Kept<K, Option<Fitted>, C> {
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, id: K) {
        self.fits.seed(id.clone());
        self.shortest.seed(id);
    }
}

impl<K: std::hash::Hash + Eq + Clone, V: Clone + Sync, C: Key> Kept<K, V, C> {
    #[cfg(any(test, feature = "test-support"))]
    pub fn holds(&self, id: &K) -> bool {
        self.fits.holds(id) || self.shortest.holds(id) || self.widest.holds(id)
    }

    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.fits.retain(&keep);
        self.shortest.retain(&keep);
        self.widest.retain(&keep);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn builtin_budgets() -> Budgets {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../builtin/dnd2024-definitions/rules/combat_encounters_step_2_determine_your_xp_budget.md"
    ))
    .unwrap();
    let entry = Entry::parse("rule.md", &text).unwrap();
    Budgets::of_rule(&entry.fields["splat_rule"]).expect("the table in the package reads")
}

#[cfg(any(test, feature = "test-support"))]
pub fn party_of(levels: &[u64]) -> BTreeMap<uuid::Uuid, Option<u64>> {
    levels
        .iter()
        .map(|level| (uuid::Uuid::new_v4(), Some(*level)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difficulty_line_gives_way_in_one_order() {
        let fits = |room: usize| move |text: &str| text.chars().count() <= room;
        let low = Difficulty {
            xp: 400,
            rating: Some(Rating {
                word: Word::Low,
                budgets: [2800, 4200, 6400],
                xp: 400,
                characters: 5,
                levels: (3, 3),
                party: Weighed::Roster,
            }),
            ..Difficulty::default()
        };
        let typed = |party: usize, members: &[(usize, &str)]| Summary {
            party,
            members: members
                .iter()
                .map(|(count, name)| {
                    Member::new(*count, *name, ["Nameless Thing", "Wisp"].contains(name))
                })
                .collect(),
            facts: Vec::new(),
        };
        let summary = typed(5, &[(2, "Cinder Wolf"), (1, "Ember Cultist")]);
        let ready = Line::roster(&low, &summary);
        let at = |room| ready.fit(fits(room)).unwrap().text();
        let whole = "5 party · 2 × Cinder Wolf, 1 × Ember Cultist · XP 400 · Low (up to 2,800)";
        assert_eq!(at(200), whole);
        assert!(!ready.fit(fits(200)).unwrap().cut);
        let steps = [
            "2 × Cinder Wolf, 1 × Ember Cultist · XP 400 · Low (up to 2,800)",
            "2 × Cinder Wolf, 1 × Ember Cultist · XP 400 · Low",
            "2 × Cinder Wolf, 1 × Ember Cultist · Low",
        ];
        assert_eq!(at(whole.chars().count() - 1), steps[0]);
        for (step, next) in steps.iter().zip(&steps[1..]) {
            assert_eq!(at(step.chars().count() - 1), *next);
        }
        assert_eq!(at(39), "2 × Cinder Wolf, … · Low");
        assert_eq!(at(20), "… · Low");
        for room in [4, 1] {
            let text = at(room);
            assert!(text.chars().count() <= room, "{room}: {text:?}");
        }
        let named_party = Line::roster(
            &low,
            Summary::from_built("Party Crashers · 2 × Cinder Wolf"),
        );
        assert_eq!(
            named_party.fit(fits(52)).unwrap().text(),
            "Party Crashers · 2 × Cinder Wolf · XP 400 · Low"
        );
        let patrol = || FightAfter {
            side: "Enemies",
            members: "3 members",
            worth: "XP 150",
        };
        assert_eq!(patrol().facts(), "Enemies · 3 members · XP 150");
        let arrivals = Line::fight_after(&low, patrol());
        let at = |room| arrivals.fit(fits(room)).unwrap().text();
        assert_eq!(
            at(200),
            "Enemies · 3 members · Fight after: XP 400 · Low (up to 2,800)"
        );
        assert_eq!(at(60), "Enemies · 3 members · Fight after: XP 400 · Low");
        assert_eq!(at(46), "Enemies · Fight after: XP 400 · Low");
        assert_eq!(at(34), "Fight after: XP 400 · Low");
        assert_eq!(at(24), "Fight after: Low");
        for room in [10, 3] {
            assert!(!at(room).contains("Patrol"), "{room}: {}", at(room));
        }
        assert!(
            Line::roster(&Difficulty::default(), &summary)
                .fit(fits(200))
                .is_none()
        );
        let none = Difficulty::default();
        let facts = Line::fight_after(&none, patrol());
        assert_eq!(
            facts.fit(fits(200)).unwrap().text(),
            "Enemies · 3 members · XP 150"
        );
        assert_eq!(facts.fit(fits(20)).unwrap().text(), "Enemies · XP 150");
        let unknown = Difficulty {
            missing: Some(Missing {
                what: Unknown::Xp,
                at: vec![2],
                names: vec!["Nameless Thing".into(), "Wisp".into()],
            }),
            ..Difficulty::default()
        };
        let mixed = Line::roster(&unknown, &summary);
        let at = |room| mixed.fit(fits(room)).unwrap().text();
        assert_eq!(
            at(200),
            "5 party · 2 × Cinder Wolf, 1 × Ember Cultist · XP not known: Nameless Thing and 1 more"
        );
        assert_eq!(
            at(80),
            "2 × Cinder Wolf, 1 × Ember Cultist · XP not known: Nameless Thing and 1 more"
        );
        assert_eq!(
            at(64),
            "2 × Cinder Wolf, … · XP not known: Nameless Thing and 1 more"
        );
        assert_eq!(at(45), "… · XP not known: Nameless Thing and 1 more");
        assert_eq!(at(32), "… · XP not known: Na… and 1 more");
        let lone = Difficulty {
            missing: Some(Missing {
                what: Unknown::Xp,
                at: vec![0],
                names: vec!["Nameless Thing".into()],
            }),
            ..Difficulty::default()
        };
        let visitor = Line::roster(&lone, typed(5, &[(1, "Nameless Thing")]));
        let at = |room| visitor.fit(fits(room)).unwrap().text();
        assert_eq!(at(200), "5 party · 1 × Nameless Thing · XP not known");
        assert_eq!(at(36), "1 × Nameless Thing · XP not known");
        assert_eq!(at(32), "… · XP not known: Nameless Thing");
        assert!(!visitor.fit(fits(200)).unwrap().cut);
        let two = Line::roster(&unknown, typed(5, &[(1, "Nameless Thing"), (1, "Ox")]));
        assert_eq!(
            two.fit(fits(200)).unwrap().text(),
            "5 party · 1 × Nameless Thing, 1 × Ox · XP not known: Nameless Thing and 1 more"
        );
        let both = Line::roster(&unknown, typed(5, &[(1, "Nameless Thing"), (1, "Wisp")]));
        let at = |room| both.fit(fits(room)).unwrap().text();
        assert_eq!(
            at(200),
            "5 party · 1 × Nameless Thing, 1 × Wisp · XP not known"
        );
        assert_eq!(at(42), "1 × Nameless Thing, … · XP not known: Wisp");
        let ghost = Difficulty {
            missing: Some(Missing {
                what: Unknown::Xp,
                at: vec![3],
                names: vec!["Ghost of the Mill".into()],
            }),
            ..Difficulty::default()
        };
        let joining = Line::fight_after(&ghost, patrol());
        assert_eq!(
            joining.fit(fits(200)).unwrap().text(),
            "Enemies · 3 members · Fight after: no XP for Ghost of the Mill"
        );
        assert_eq!(
            joining.fit(fits(44)).unwrap().text(),
            "Fight after: no XP for Ghost of the Mill"
        );
        let comma = Summary {
            party: 5,
            members: vec![
                Member::new(2, "Cinder Wolf", false),
                Member::new(1, "Ghost, of the Mill", true),
            ],
            facts: Vec::new(),
        };
        let ghost = Difficulty {
            missing: Some(Missing {
                what: Unknown::Xp,
                at: vec![2],
                names: vec!["Ghost, of the Mill".into()],
            }),
            ..Difficulty::default()
        };
        let typed = Line::roster(&ghost, &comma);
        let at = |room| typed.fit(fits(room)).unwrap().text();
        assert_eq!(
            at(200),
            "5 party · 2 × Cinder Wolf, 1 × Ghost, of the Mill · XP not known: Ghost, of the Mill"
        );
        for room in (1..=80).rev() {
            let text = at(room);
            assert!(text.chars().count() <= room, "{room}: {text}");
            assert!(
                text.matches("Ghost").count() <= 1 + usize::from(text.contains("1 × Ghost")),
                "the name once in the reason at {room}: {text}"
            );
            assert!(
                !text.contains("1 × Ghost,…") && !text.contains("Ghost, …"),
                "never half a member at {room}: {text}"
            );
            if text.contains("1 × Ghost") {
                assert!(text.contains("1 × Ghost, of the Mill"), "{room}: {text}");
            }
        }
        assert_eq!(
            at(53),
            "2 × Cinder Wolf, … · XP not known: Ghost, of the Mill"
        );
        assert_eq!(at(40), "… · XP not known: Ghost, of the Mill");
        let built = Line::roster(&low, Summary::from_built("5 party · 1 × Ghost, 02 × Echo"));
        let at = |room| built.fit(fits(room)).unwrap().text();
        assert_eq!(
            at(200),
            "5 party · 1 × Ghost, 02 × Echo · XP 400 · Low (up to 2,800)"
        );
        let words = "1 × Ghost, 02 × Echo";
        for room in (1..=70).rev() {
            let text = at(room);
            let shown = text
                .split(" · ")
                .find(|part| part.starts_with("1 ×"))
                .unwrap_or("");
            assert!(
                shown.is_empty()
                    || shown == words
                    || shown
                        .strip_suffix('…')
                        .is_some_and(|cut| words.starts_with(cut.trim_end())),
                "built words at {room}: {text}"
            );
            assert!(!text.contains(" 2 × Echo"), "{room}: {text}");
        }
        assert_eq!(at(40), "1 × Ghost, 02 × Echo · XP 400 · Low");
        assert_eq!(at(30), "1 × Ghost, 02 × Echo · Low");
        assert_eq!(at(20), "1 × Ghost, … · Low");
        let long = Line::roster(
            &low,
            Summary::from_built("5 party · 1 × Goblin, 1 × Ashen Warden of the Ninth Gate"),
        );
        let at = |room| long.fit(fits(room)).unwrap().text();
        assert_eq!(at(30), "1 × Goblin, … · Low");
        assert_eq!(at(7), "… · Low");
        let arrivals = Line::fight_after(&low, patrol());
        let narrow = arrivals.fit_or_wrap(fits(10)).unwrap();
        assert_eq!(
            (narrow.text().as_str(), narrow.wrap),
            ("Fight after: Low", true)
        );
        let room = arrivals.fit_or_wrap(fits(16)).unwrap();
        assert_eq!(
            (room.text().as_str(), room.wrap),
            ("Fight after: Low", false)
        );
        for width in 1..=80 {
            let fitted = arrivals.fit_or_wrap(fits(width)).unwrap();
            assert!(
                fitted.text().contains("Fight after: ") && !fitted.text().contains('…'),
                "{width}: {}",
                fitted.text()
            );
        }
        assert_eq!(
            Line::fight_after(&low, patrol()).shortest().unwrap().text(),
            "Fight after: Low"
        );
        assert_eq!(
            Line::fight_after(&ghost, patrol())
                .shortest()
                .unwrap()
                .text(),
            "Fight after: XP not known"
        );
    }

    #[test]
    fn the_word_compares_the_xp_with_the_party_budget_from_the_rules() {
        let scale = Scale {
            budgets: Some(builtin_budgets()),
            party: party_of(&[3; 5]),
            stated: Some(Stated { count: 2, level: 9 }),
        };
        let weigh =
            |party: &[Option<u64>], foes: &[Option<u64>]| scale.weigh(party, foes.iter().copied());
        let five = [Some(3); 5];
        let low = weigh(&five, &[Some(450), Some(100), Some(200)]);
        let rating = low.rating.as_ref().unwrap();
        assert_eq!(
            (rating.word, rating.budgets),
            (Word::Low, [750, 1125, 2000])
        );
        assert_eq!(rating.form(false), "XP 750 · Low");
        assert_eq!(low.form().as_deref(), Some("XP 750 · Low (up to 750)"));
        assert_eq!(
            rating.budget_line(),
            "Budget for 5 at level 3: Low 750 · Moderate 1,125 · High 2,000"
        );
        let word = |party: &[Option<u64>], foes: &[Option<u64>]| {
            weigh(party, foes).rating.map(|rating| rating.word)
        };
        assert_eq!(word(&five, &[Some(751)]), Some(Word::Moderate));
        assert_eq!(word(&five, &[Some(2000)]), Some(Word::High));
        let above = weigh(&five, &[Some(2400)]).rating.unwrap();
        assert_eq!(
            (above.word, above.form(true).as_str()),
            (Word::AboveHigh, "XP 2,400 · Above High")
        );
        let mixed = weigh(&[Some(3), Some(4)], &[Some(50)]).rating.unwrap();
        assert_eq!(mixed.budgets, [400, 600, 900]);
        assert!(
            mixed
                .budget_line()
                .starts_with("Budget for 2 at levels 3 to 4:")
        );
        let stand_in = weigh(&[], &[Some(50)]).rating.unwrap();
        assert!(
            stand_in
                .budget_line()
                .starts_with("Budget for the party of 5 at level 3:"),
            "the campaign's party comes before a stated one"
        );
        let stated = Scale {
            party: BTreeMap::new(),
            ..scale.clone()
        };
        let weighed = stated.weigh(&[], [Some(50)]).rating.unwrap();
        assert_eq!(
            weighed.budgets,
            weigh(&[Some(9), Some(9)], &[Some(50)])
                .rating
                .unwrap()
                .budgets,
            "as two at level 9 on the roster"
        );
        assert!(
            weighed
                .budget_line()
                .starts_with("Budget for a stated party of 2 at level 9:"),
            "{}",
            weighed.budget_line()
        );
        assert_eq!(
            stated.weigh(&[Some(3)], [Some(50)]).rating.unwrap().party,
            Weighed::Roster
        );
        let none = Scale {
            stated: None,
            ..stated
        };
        assert_eq!(none.weigh(&[], [Some(50)]).rating, None);
    }

    #[test]
    fn nothing_shows_when_an_input_is_not_known() {
        let scale = Scale {
            budgets: Some(builtin_budgets()),
            party: BTreeMap::new(),
            stated: None,
        };
        let five = [Some(3); 5];
        let unknown = scale.weigh(&five, [Some(100), None, None]);
        let missing = |what, at: &[usize]| {
            Some(Missing {
                what,
                at: at.to_vec(),
                names: Vec::new(),
            })
        };
        assert_eq!(unknown.form().as_deref(), Some("XP not known"));
        assert_eq!(
            (unknown.xp, unknown.rating, unknown.missing),
            (100, None, missing(Unknown::Xp, &[1, 2]))
        );
        let named = scale
            .weigh(&five, [Some(100), None, None, None])
            .named(|_, at| Some(["Ox", "Nameless Thing", "Nameless Thing", "Wisp"][at].into()));
        assert_eq!(
            named
                .missing
                .as_ref()
                .and_then(|missing| missing.words())
                .as_deref(),
            Some("XP not known: Nameless Thing and 1 more")
        );
        let fitted = |room: usize| {
            named
                .missing
                .as_ref()
                .and_then(|missing| missing.fitted(|words| words.chars().count() <= room))
        };
        assert_eq!(
            fitted(39).as_deref(),
            Some("XP not known: Nameless Thing and 1 more")
        );
        assert_eq!(
            fitted(38).as_deref(),
            Some("XP not known: Nameless Thi… and 1 more")
        );
        assert_eq!(
            fitted(34).as_deref(),
            Some("XP not known: Nameless… and 1 more")
        );
        assert_eq!(fitted(27).as_deref(), Some("XP not known: N… and 1 more"));
        assert_eq!(fitted(26).as_deref(), Some("XP not known"));
        let level = scale.weigh(&[Some(3), None], [Some(100)]);
        assert_eq!(
            (level.rating.clone(), level.missing.clone()),
            (None, missing(Unknown::Level, &[1]))
        );
        assert_eq!(
            Line::roster(&level, Summary::default())
                .fit(|_| true)
                .map(|line| line.text())
                .as_deref(),
            Some("Level not known")
        );
        let named =
            level.named(|what, at| (what == Unknown::Level && at == 1).then(|| "Mira".into()));
        assert_eq!(
            named.missing.and_then(|missing| missing.words()).as_deref(),
            Some("Level not known: Mira")
        );
        assert_eq!(scale.weigh(&[], [Some(100)]).rating, None);
        assert_eq!(scale.weigh(&five, []).form(), None);
        assert_eq!(scale.weigh(&[Some(21)], [Some(100)]).form(), None);
        let no_table = Scale {
            budgets: None,
            party: party_of(&[3]),
            stated: None,
        };
        assert_eq!(no_table.weigh(&five, [Some(100)]).rating, None);
        assert_eq!(no_table.weigh(&[None], [None]).missing, None);
        assert_eq!(
            Budgets::of_rule(
                &serde_yaml_ng::from_str("{implementation: dnd2024:other, parameters: {}}")
                    .unwrap()
            ),
            None
        );
    }
}
