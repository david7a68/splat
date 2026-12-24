//! How a fight’s XP compares with the party’s XP budget.

use serde::Deserialize;
use serde_yaml_ng::Value;
use splat::content::Entry;
use std::collections::BTreeMap;

pub const CONTRACT: &str = "dnd2024:rules_combat_encounters_step_2_determine_your_xp_budget";

pub fn creature_xp(entry: &Entry) -> Option<u64> {
    crate::library::presentation::challenge_text(entry).and_then(splat::content::challenge::xp)
}

pub fn character_level(entry: &Entry) -> Option<Option<u64>> {
    let sheet = entry.fields.get("splat_character")?;
    Some(sheet.get("level").and_then(Value::as_u64))
}

/// The highest challenge rating with at most this XP.
pub fn rating_within(xp: u64) -> Option<f64> {
    let whole = (1..=30).map(|rating| rating.to_string());
    let names = ["0", "1/8", "1/4", "1/2"].map(str::to_owned);
    let names = names.into_iter().chain(whole);
    let within = names.take_while(|name| {
        splat::content::challenge::Rating::new(name).is_some_and(|rating| rating.xp <= xp)
    });
    splat::content::creature_filter::challenge_value(&within.last()?)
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
    /// An XP that is equal to a budget still has its word.
    fn of(xp: u64, budgets: &[u64; 3]) -> Self {
        match budgets.iter().position(|budget| xp <= *budget) {
            Some(0) => Self::Low,
            Some(1) => Self::Moderate,
            Some(_) => Self::High,
            None => Self::AboveHigh,
        }
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Low => Some(Self::Moderate),
            Self::Moderate => Some(Self::High),
            Self::High => Some(Self::AboveHigh),
            Self::AboveHigh => None,
        }
    }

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
    /// `XP not known: Cinder Wolf and 1 more`.
    pub fn words(&self) -> Option<String> {
        let first = self.names.first()?;
        let more = match self.names.len() - 1 {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        Some(format!("{}: {first}{more}", self.short()))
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
            (Some(rating), _) => Some(rating.parts()),
            (None, Some(missing)) => Some(vec![(missing.short().to_owned(), false)]),
            (None, None) => None,
        }
    }

    /// For the heading of a roster: the word, and the XP with the room that is left. Without a word,
    /// the XP that is known and how many creatures it leaves out.
    pub fn of_roster(&self) -> Option<(Option<&'static str>, String)> {
        let xp = xp_words(self.xp);
        let without = match (self.unknown, &self.rating) {
            (0, Some(rating)) => {
                let room = rating.room().map(|room| format!(" · {room}"));
                return Some((Some(rating.word.text()), xp + &room.unwrap_or_default()));
            }
            (0, None) => return Some((None, self.missing.as_ref()?.short().to_owned())),
            (1, _) => "1 creature has".to_owned(),
            (more, _) => format!("{more} creatures have"),
        };
        Some((None, format!("{xp} · {without} unknown XP")))
    }

    /// The rating, or what is not known and of whom.
    pub fn form(&self) -> Option<String> {
        match (&self.rating, &self.missing) {
            (Some(rating), _) => Some(rating.form()),
            (None, Some(missing)) => missing.words().or(Some(missing.short().into())),
            (None, None) => None,
        }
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

    /// The top of the High budget of this party.
    pub fn most_xp(&self, roster: &[Option<u64>]) -> Option<u64> {
        let (party, weighed) = self.weighed_party(roster);
        Some(self.rate(&party, 0, weighed)?.budgets[2])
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
        Some(Rating {
            word: Word::of(xp, &budgets),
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
    pub fn parts(&self) -> Vec<Part> {
        vec![
            (format!("{} · ", xp_words(self.xp)), false),
            (self.word.text().to_owned(), true),
        ]
    }

    pub fn form(&self) -> String {
        self.parts().into_iter().map(|(words, _)| words).collect()
    }

    /// The XP that still has this word: `2,400 to Moderate`.
    pub fn room(&self) -> Option<String> {
        let next = self.word.next()?.text();
        let left = self.budgets[self.word as usize] - self.xp;
        Some(format!(
            "{} to {next}",
            crate::encounter_run::grouped_number(left)
        ))
    }

    /// The same party against `xp` more.
    pub fn after(&self, xp: u64) -> Self {
        let xp = self.xp.saturating_add(xp);
        Self {
            word: Word::of(xp, &self.budgets),
            xp,
            ..self.clone()
        }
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

/// Creatures of one name and base in a roster.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Member {
    pub count: usize,
    pub name: String,
}

impl Member {
    pub fn words(&self) -> String {
        format!(
            "{} × {}",
            crate::design::count(self.count, "", ""),
            self.name
        )
    }

    /// The words without a count of one.
    pub fn short(&self) -> String {
        match self.count {
            1 => self.name.clone(),
            _ => self.words(),
        }
    }
}

/// Who is in a roster, in one line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Summary {
    pub party: usize,
    /// The players of the campaign that a fight with some of them does not have.
    pub missing: usize,
    pub members: Vec<Member>,
    pub facts: Vec<&'static str>,
}

impl Summary {
    /// The creatures, for a line beside the party.
    pub fn text(&self) -> String {
        self.line(0, Member::words)
    }

    pub fn ledger_text(&self) -> String {
        self.line(self.party, Member::short)
    }

    fn line(&self, party: usize, words: fn(&Member) -> String) -> String {
        let party = (party > 0).then(|| match self.missing {
            0 => crate::design::count(party, "party", "party"),
            missing => format!("{party} of {} party", party + missing),
        });
        let members: Vec<_> = self.members.iter().map(words).collect();
        let members = (!members.is_empty()).then(|| members.join(", "));
        let facts = self.facts.iter().map(|fact| (*fact).to_owned());
        let parts: Vec<_> = party.into_iter().chain(members).chain(facts).collect();
        parts.join(" · ")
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
        assert_eq!(low.form().as_deref(), Some("XP 750 · Low"));
        assert_eq!(scale.most_xp(&five), Some(2000));
        let ratings = [0, 25, 2000, u64::MAX].map(rating_within);
        assert_eq!(ratings, [None, Some(0.125), Some(5.), Some(30.)]);
        assert_eq!(rating.room().as_deref(), Some("0 to Moderate"));
        let wave = rating.after(100);
        assert_eq!(wave.form(), "XP 850 · Moderate");
        assert_eq!(wave.room().as_deref(), Some("275 to High"));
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
            (above.word, above.form().as_str(), above.room()),
            (Word::AboveHigh, "XP 2,400 · Above High", None)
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
        let level = scale.weigh(&[Some(3), None], [Some(100)]);
        assert_eq!(
            (level.rating.clone(), level.missing.clone()),
            (None, missing(Unknown::Level, &[1]))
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
