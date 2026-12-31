//! The party at a glance: each member's numbers, and which of them fit on one line.
use crate::combat_sync::fraction;
use crate::design::{self, Color};
use splat_combat::encounter_run::effect::Condition;
use std::collections::BTreeMap;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Default)]
pub struct Glance {
    pub id: String,
    /// The note of the member, which Lookup reads. A sheet that Splat never read has none.
    pub note: Option<Uuid>,
    pub name: String,
    pub first_name: String,
    pub short_name: String,
    pub by_hand: bool,
    pub portrait: Option<PathBuf>,
    pub hp: Option<i64>,
    pub max_hp: Option<i64>,
    pub temp: i64,
    pub ac: Option<i64>,
    pub perception: Option<i64>,
    pub insight: Option<i64>,
    pub investigation: Option<i64>,
    pub spell_dc: Option<i64>,
    pub conditions: Vec<Condition>,
    pub hp_from: HpFrom,
    pub temp_from: HpFrom,
    /// The HP comes from another place than most members' HP.
    pub hp_apart: bool,
}

/// What supplies a member's HP, strongest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum HpFrom {
    Fight,
    Tonight(String),
    LongRest,
    /// The DM set it on the Party page.
    Page,
    #[default]
    Sheet,
    /// A member made by hand starts at the saved maximum.
    Maximum,
}

impl HpFrom {
    pub fn words(&self) -> Option<&str> {
        match self {
            Self::Fight => Some("the open fight"),
            Self::Tonight(name) => Some(name),
            Self::LongRest => Some("the long rest"),
            Self::Page => Some("the Party page"),
            Self::Sheet | Self::Maximum => None,
        }
    }

    pub fn label(&self) -> Option<String> {
        match self {
            Self::Maximum => Some("HP is the maximum".into()),
            _ => self.words().map(|source| format!("HP from {source}")),
        }
    }

    /// How the source stands behind the HP: HP is after an event and from a place.
    pub fn phrase(&self) -> Option<String> {
        let before = match self {
            Self::Fight | Self::Page => "from",
            _ => "after",
        };
        Some(format!("{before} {}", self.words()?))
    }
}

/// The facts behind the source line. The sheet age and connection stay live.
pub struct Sources {
    pub common: HpFrom,
    pub(crate) by_hand: bool,
    pub(crate) apart: Vec<String>,
}

impl Sources {
    pub fn of(glances: &[Glance]) -> Self {
        let apart = glances.iter().filter(|member| member.hp_apart);
        Self {
            common: common_source(glances),
            by_hand: !glances.is_empty() && glances.iter().all(|member| member.by_hand),
            apart: apart
                .take(2)
                .map(|member| member.first_name.clone())
                .collect(),
        }
    }
}

pub struct Source {
    pub icon: &'static str,
    pub word: String,
    pub short: &'static str,
    pub sheet_age: Option<String>,
    pub color: Color,
}

const PORTRAIT: f32 = 24.0;

pub fn known(n: Option<i64>) -> String {
    n.map_or_else(|| "—".to_owned(), |n| n.to_string())
}

impl Glance {
    pub(crate) fn shorten_names(party: &mut [Self]) {
        let words = |name: &str| name.split_whitespace().collect::<Vec<_>>().join(" ");
        let names: Vec<String> = party.iter().map(|member| words(&member.name)).collect();
        for (at, member) in party.iter_mut().enumerate() {
            let name = &names[at];
            let first = name.split(' ').next().unwrap_or_default();
            let others = names.iter().enumerate().filter(|(other, _)| *other != at);
            let (mut shared, mut same_first) = (0, false);
            for (_, other) in others {
                let pairs = name.chars().zip(other.chars());
                let same = pairs.take_while(|(a, b)| a.eq_ignore_ascii_case(b)).count();
                shared = shared.max(same);
                let theirs = other.split(' ').next().unwrap_or_default();
                same_first |= theirs.eq_ignore_ascii_case(first);
            }
            let length = first.chars().count();
            let take = if same_first {
                shared + 1 + usize::from(name.chars().nth(shared) == Some(' '))
            } else {
                length.min(shared + 1)
            };
            let prefix: String = name.chars().take(take).collect();
            let whole = prefix == *name || take == length;
            member.short_name = if whole { prefix } else { format!("{prefix}.") };
            member.first_name = if same_first {
                member.short_name.clone()
            } else {
                first.to_owned()
            };
        }
    }

    /// A note made by hand supplies a maximum, never a sheet reading.
    fn source(&self) -> &HpFrom {
        if self.by_hand && self.hp.is_some() && self.hp_from == HpFrom::Sheet {
            &HpFrom::Maximum
        } else {
            &self.hp_from
        }
    }

    /// The page says the source of most members once. Of two that are equal, the stronger is it.
    pub(crate) fn mark_sources(party: &mut [Self]) {
        let mut counts = BTreeMap::<_, usize>::new();
        for member in party.iter().filter(|member| member.hp.is_some()) {
            *counts.entry(member.source().clone()).or_default() += 1;
        }
        let most = counts.into_iter().rev().max_by_key(|(_, count)| *count);
        for member in party {
            let common = most
                .as_ref()
                .is_none_or(|(from, _)| from == member.source());
            member.hp_apart = member.hp.is_some() && !common;
        }
    }

    /// In the order that a DM asks for them. The bar leaves out the last ones ([`fit`]).
    pub fn stats(&self) -> Vec<(&'static str, Option<i64>)> {
        let stats = [
            ("PP", self.perception),
            ("AC", self.ac),
            ("Ins", self.insight),
        ];
        let dc = self.spell_dc.map(|dc| ("DC", Some(dc)));
        stats.into_iter().chain(dc).collect()
    }

    pub fn condition_words(&self) -> String {
        let words: Vec<_> = self.conditions.iter().map(Condition::words).collect();
        words.join(" · ")
    }

    /// The conditions, from the fullest words down: with their times, the names alone, and the
    /// first names with the number of the others (`Prone +1`). Empty without a condition.
    pub fn condition_forms(&self) -> Vec<String> {
        let names: Vec<_> = self.conditions.iter().map(Condition::name).collect();
        let first = |shown: usize| {
            let words = names[..shown].join(" · ");
            match names.len() - shown {
                0 => words,
                more => format!("{words} +{more}"),
            }
        };
        let with_times = (!names.is_empty()).then(|| self.condition_words());
        let names = (1..=names.len()).rev().map(first);
        with_times.into_iter().chain(names).collect()
    }

    /// What supplies the HP. A character made by hand has the maximum until a fight or a rest.
    pub fn hp_source(&self) -> Option<String> {
        match self.source() {
            HpFrom::Sheet if self.hp.is_some() => Some("from the sheet".into()),
            from => from.phrase(),
        }
    }

    /// Temporary HP can still come from a fight after the DM corrects HP, or vice versa.
    pub fn separate_temp(&self) -> Option<String> {
        if self.temp <= 0 || self.temp_from == self.hp_from {
            return None;
        }
        let source = self
            .temp_from
            .phrase()
            .unwrap_or_else(|| "from the sheet".into());
        Some(format!("Temp HP {} {source}", self.temp))
    }

    /// The short source on Party. Sheets are the default until another source needs a name.
    pub fn source_label(&self, alone: bool) -> Option<String> {
        let temp = self.separate_temp();
        if !alone && !self.hp_apart && temp.is_none() {
            return None;
        }
        let sheet = || (self.hp_apart || temp.is_some()).then(|| "HP from the sheet".into());
        let label = self.source().label().or_else(sheet)?;
        Some(match temp {
            Some(temp) => format!("{label} · {temp}"),
            None => label,
        })
    }

    pub fn hp_line(&self) -> String {
        let mut hp = vec![format!(
            "HP {}",
            fraction(known(self.hp), known(self.max_hp))
        )];
        hp.extend(design::hp_word(self.hp, self.max_hp).map(|(_, word, _)| word.to_owned()));
        let separate = self.separate_temp();
        hp.extend((self.temp > 0 && separate.is_none()).then(|| format!("Temp HP {}", self.temp)));
        hp.extend(
            self.hp_source()
                .or_else(|| self.hp.map(|_| "at maximum".into())),
        );
        hp.extend(separate);
        hp.join(" · ")
    }

    pub fn facts(&self) -> Vec<String> {
        let dc = self.spell_dc.map(|dc| format!(" · Spell save DC {dc}"));
        let conditions: Vec<_> = self.conditions.iter().map(Condition::words).collect();
        vec![
            self.hp_line(),
            format!("AC {}{}", known(self.ac), dc.unwrap_or_default()),
            format!(
                "Passive Perception {} · Insight {} · Investigation {}",
                known(self.perception),
                known(self.insight),
                known(self.investigation)
            ),
            if conditions.is_empty() {
                "No conditions".to_owned()
            } else {
                conditions.join(", ")
            },
        ]
    }
}

/// Where most members' HP comes from.
pub fn common_source(party: &[Glance]) -> HpFrom {
    let mut party = party.iter();
    let common = party.find(|member| member.hp.is_some() && !member.hp_apart);
    common.map_or(HpFrom::Sheet, |member| member.source().clone())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Names {
    First,
    Initial,
}

/// One way to draw every member in the bar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Step {
    pub shown: usize,
    pub portrait: bool,
    pub names: Names,
    pub state_word: bool,
}

const fn step(shown: usize, portrait: bool, names: Names, state_word: bool) -> Step {
    Step {
        shown,
        portrait,
        names,
        state_word,
    }
}

/// From the fullest down: DC and Insight go first, then the portraits, AC, the words of the HP
/// state and of temporary HP, the whole names, and passive Perception last. HP and the state's
/// icon always stay.
pub const STEPS: [Step; 8] = [
    step(4, true, Names::First, true),
    step(3, true, Names::First, true),
    step(2, true, Names::First, true),
    step(2, false, Names::First, true),
    step(1, false, Names::First, true),
    step(1, false, Names::First, false),
    step(1, false, Names::Initial, false),
    step(0, false, Names::Initial, false),
];
pub const LEAST: Step = STEPS[STEPS.len() - 1];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    pub first: Option<f32>,
    pub initial: Option<f32>,
    pub hp: f32,
    pub temp: Option<f32>,
    pub short_temp: Option<f32>,
    pub full_word: Option<f32>,
    pub icon_word: Option<f32>,
    pub stats: Vec<f32>,
    /// The forms of the conditions, each with its width.
    pub conditions: Vec<(String, f32)>,
    /// The name and the HP, for a member that the bar has no room for.
    pub words: String,
}

impl Measured {
    /// The temporary HP says `+5 temp` while the HP state has its word, else `+5`.
    pub fn temp(&self, word: bool) -> Option<f32> {
        if word { self.temp } else { self.short_temp }
    }

    pub fn width(&self, step: Step) -> f32 {
        let name = match step.names {
            Names::First => self.first,
            Names::Initial => self.initial,
        };
        let word = if step.state_word {
            self.full_word
        } else {
            self.icon_word
        };
        let after = |gap: f32, part: Option<f32>| part.map_or(0.0, |width| gap + width);
        let stats = self.stats.iter().take(step.shown);
        design::XS * 2.0
            + after(design::XS, step.portrait.then_some(PORTRAIT))
            + after(design::S, name)
            + self.hp
            + after(design::XS, self.temp(step.state_word))
            + after(design::S, word)
            + stats.map(|width| design::S + width).sum::<f32>()
    }
}

/// How the bar draws its members, and how many of them. `more` is the width of `N more`.
pub fn fit(items: &[Measured], room: f32, gap: f32, more: impl Fn(usize) -> f32) -> (Step, usize) {
    // Where each member ends.
    let ends = |step: Step| {
        items.iter().scan(-gap, move |end, item| {
            *end += gap + item.width(step);
            Some(*end)
        })
    };
    let all = |step| ends(step).last().unwrap_or_default() <= room;
    if let Some(step) = STEPS.into_iter().find(|step| all(*step)) {
        return (step, items.len());
    }
    let ends = Vec::from_iter(ends(LEAST));
    let counts = |kept: usize| gap + more(items.len() - kept) + 2.0 * design::XS;
    let mut kept = (1..items.len()).rev();
    let kept = kept.find(|kept| ends[kept - 1] + counts(*kept) <= room);
    (LEAST, kept.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_party_names_one_source_and_a_member_only_another() {
        let member = |hp, by_hand, hp_from| Glance {
            hp,
            by_hand,
            hp_from,
            ..Glance::default()
        };
        let read = Some(9);
        let words = |party: &[Glance]| {
            crate::party::Party::default()
                .glance_source(&Sources::of(party))
                .word
        };
        assert_eq!(words(&[member(read, true, HpFrom::Sheet)]), "At maximum HP");
        let mut party = vec![
            member(None, false, HpFrom::Sheet),
            member(read, true, HpFrom::Sheet),
            member(read, false, HpFrom::Sheet),
            member(read, false, HpFrom::Fight),
        ];
        let apart = |party: &mut Vec<Glance>| {
            Glance::mark_sources(party);
            Vec::from_iter(party.iter().map(|member| member.hp_apart))
        };
        party[1].first_name = "Cal".into();
        party[2].first_name = "Oren".into();
        assert_eq!(apart(&mut party), [false, true, true, false]);
        assert_eq!(common_source(&party), HpFrom::Fight);
        assert_eq!(words(&party), "HP sources vary by character");
        party[2].hp_from = HpFrom::Fight;
        assert_eq!(apart(&mut party), [false, true, false, false]);
        assert_eq!(words(&party), "From the open fight, except Cal");
        party[1].hp_from = HpFrom::Fight;
        assert_eq!(apart(&mut party), [false; 4]);
        assert_eq!(words(&party), "From the open fight");
        party[2].hp_from = HpFrom::Sheet;
        assert_eq!(apart(&mut party), [false, false, true, false]);
        assert_eq!(words(&party), "From the open fight, except Oren");
        party[2].hp_from = HpFrom::LongRest;
        party.push(member(read, false, HpFrom::Fight));
        party.push(member(read, false, HpFrom::Tonight("Ambush".into())));
        apart(&mut party);
        assert_eq!(words(&party), "HP sources vary by character");
        party.truncate(4);
        party[1].hp_from = HpFrom::Sheet;
        party[2].hp_from = HpFrom::Sheet;
        party.push(member(read, false, HpFrom::Sheet));
        assert_eq!(apart(&mut party), [false, true, false, true, false]);
        assert_eq!(common_source(&party), HpFrom::Sheet);
    }

    /// One member's measured parts: Bloodied members have the state's word.
    fn member(bloodied: bool) -> Measured {
        Measured {
            first: Some(60.0),
            initial: Some(14.0),
            hp: 40.0,
            full_word: bloodied.then_some(50.0),
            icon_word: bloodied.then_some(12.0),
            // PP, AC, Ins, DC.
            stats: vec![38.0, 34.0, 36.0, 32.0],
            ..Default::default()
        }
    }

    fn party(count: usize, bloodied: usize) -> Vec<Measured> {
        (0..count).map(|at| member(at < bloodied)).collect()
    }

    /// `N more`'s width.
    fn more(_: usize) -> f32 {
        50.0
    }

    /// Where a step stands in the order, fullest first.
    fn level(step: Step) -> usize {
        STEPS.iter().position(|other| *other == step).unwrap()
    }

    /// The items that show and `N more` fit the room.
    fn whole(items: &[Measured], (step, kept): (Step, usize), width: f32) -> bool {
        let widths = items[..kept].iter().map(|item| item.width(step));
        let shown = widths.sum::<f32>() + design::M * kept.saturating_sub(1) as f32;
        let count = if kept == items.len() {
            0.0
        } else {
            design::M + more(items.len() - kept) + 2.0 * design::XS
        };
        shown + count <= width
    }

    #[test]
    fn no_item_is_cut_off_and_passive_perception_goes_last() {
        let glance = Glance {
            spell_dc: Some(15),
            ..Glance::default()
        };
        let shown = STEPS.map(|step| {
            let name = match step.names {
                Names::First => "Iselle",
                Names::Initial => "I.",
            };
            let state = if step.state_word { "Bloodied" } else { "icon" };
            let stats = glance.stats().into_iter().take(step.shown);
            let stats = stats.map(|(label, _)| label);
            let parts = step.portrait.then_some("portrait").into_iter();
            Vec::from_iter(parts.chain([name, state]).chain(stats)).join(" ")
        });
        assert_eq!(
            shown,
            [
                "portrait Iselle Bloodied PP AC Ins DC",
                "portrait Iselle Bloodied PP AC Ins",
                "portrait Iselle Bloodied PP AC",
                "Iselle Bloodied PP AC",
                "Iselle Bloodied PP",
                "Iselle icon PP",
                "I. icon PP",
                "I. icon",
            ]
        );
        // No item is ever cut off: at every width, the items that show are whole, and a wider
        // bar never shows a lower level or fewer players.
        for bloodied in [0, 3, 5] {
            let items = party(5, bloodied);
            let mut last = fit(&items, 300.0, design::M, more);
            assert!(whole(&items, last, 300.0), "{bloodied} Bloodied, 300");
            assert!(last.1 < 5, "the narrowest bar counts the rest");
            for width in (31..=200).map(|step| step as f32 * 10.0) {
                let fitted = fit(&items, width, design::M, more);
                assert!(whole(&items, fitted, width), "{bloodied} Bloodied, {width}");
                assert!(level(fitted.0) <= level(last.0) && fitted.1 >= last.1);
                last = fitted;
            }
            assert!(level(last.0) == 0 && last.1 == 5, "a wide bar shows all");
        }
    }
}
