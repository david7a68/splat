//! An encounter's groups with their members, and the words that describe them.
use crate::design::{self, Tone, outcome};
use splat::content::{
    Entry,
    overrides::{Base, Overrides, Resolved, Row},
    sides::Sides,
};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct GroupMember {
    pub entry: Arc<Entry>,
    pub count: u64,
    pub overrides: Overrides,
}

#[derive(Clone, Debug, Default)]
pub struct RunGroup {
    pub id: Uuid,
    pub path: String,
    pub name: String,
    pub side: String,
    pub sides: Sides,
    pub encounter: Option<Uuid>,
    pub encounter_name: Option<String>,
    pub members: Vec<GroupMember>,
    pub notes: String,
    pub xp: u64,
    pub xp_unknown: Vec<String>,
    pub unavailable: u64,
    pub unavailable_members: Vec<(usize, u64, String)>,
    /// Every reason this group cannot be added now: first the lines of `warnings`.
    pub problem: Option<String>,
    pub warnings: Vec<MemberFault>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberFault {
    pub kind: FaultKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    NotInPackages,
    /// The member's changes make a creature that cannot be, such as a maximum HP below 1.
    InvalidChange,
    /// The member can be read but not run: a D&D Beyond sheet, no maximum HP.
    CannotJoin,
    Unreadable,
}

impl FaultKind {
    pub fn tone(self) -> Tone {
        match self {
            Self::InvalidChange | Self::Unreadable => Tone::Error,
            Self::NotInPackages | Self::CannotJoin => Tone::Warning,
        }
    }
}

impl MemberFault {
    pub fn new(kind: FaultKind, text: String) -> Self {
        Self { kind, text }
    }

    pub fn tone(&self) -> Tone {
        self.kind.tone()
    }
}

impl std::ops::Deref for MemberFault {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

#[cfg(any(test, feature = "test-support"))]
impl From<&str> for MemberFault {
    fn from(text: &str) -> Self {
        Self::new(FaultKind::CannotJoin, text.to_owned())
    }
}

impl RunGroup {
    pub fn empty(id: Uuid, path: String, name: String) -> Self {
        Self {
            id,
            path,
            name,
            ..Self::default()
        }
    }

    pub fn blocked_for(&self, encounter: Option<Uuid>) -> Option<&'static str> {
        (self.encounter.is_some() && encounter.is_some() && self.encounter != encounter)
            .then_some("This group belongs to a different encounter.")
    }

    pub fn own_problems(&self) -> Vec<&str> {
        let members = self.warnings.iter().map(|fault| fault.lines().count());
        let problem = self.problem.as_deref().unwrap_or_default();
        problem.lines().skip(members.sum()).collect()
    }

    pub fn leader(&self) -> Option<Resolved> {
        let member = self.members.first()?;
        let base = Base::of(&member.entry, &self.side);
        member.overrides.resolve(&base).ok()
    }

    pub fn facts(&self, worth: bool) -> String {
        FightAfter {
            side: &design::reader::human_label(&self.side),
            members: &self.count_label(),
            worth: &if worth {
                self.xp_label()
            } else {
                String::new()
            },
        }
        .facts()
    }

    pub fn heading(&self) -> String {
        if self.joinable_count() == 0 && self.unavailable > 0 {
            return self.facts(false);
        }
        let mut words = self.facts(true);
        let has = |what: fn(&Overrides) -> bool| self.members.iter().any(|m| what(&m.overrides));
        if has(Overrides::changes_creature) {
            words += &format!(" · {}\u{a0}Changed", design::icons::CHANGED);
        }
        if has(|overrides| overrides.loot.is_some()) {
            words += " · Loot";
        }
        words
    }

    pub fn summary(&self) -> String {
        let members = self.member_summary();
        let nobody = self.joinable_count() == 0 && self.unavailable > 0;
        if nobody || members.is_empty() {
            return self.heading();
        }
        format!("{} · {members}", self.heading())
    }

    pub fn joinable_count(&self) -> u64 {
        self.members.iter().map(|member| member.count).sum()
    }

    pub fn count_label(&self) -> String {
        let all = self.joinable_count().saturating_add(self.unavailable);
        if self.unavailable_members.is_empty() {
            design::count(all as usize, "member", "members")
        } else {
            format!("{} of {all} can join", self.joinable_count())
        }
    }

    pub fn xp_label(&self) -> String {
        if self.xp_unknown.is_empty() {
            format!("XP {}", grouped_number(self.xp))
        } else if self.xp == 0 && self.members.len() == self.xp_unknown.len() {
            "XP not known".to_owned()
        } else {
            format!("XP {} + unknown", grouped_number(self.xp))
        }
    }

    pub fn member_summary(&self) -> String {
        let words = |member: &GroupMember| {
            let base = Base::of(&member.entry, &self.side);
            let resolved = member.overrides.resolve(&base);
            let mut name = resolved.map_or(base.name, |resolved| resolved.name);
            if member.overrides.name.is_some() {
                name += &format!(" (as {})", member.entry.name);
            }
            format!("{} × {name}", grouped_number(member.count))
        };
        let members: Vec<_> = self.members.iter().map(words).collect();
        match members.join(", ") {
            members if self.unavailable == 0 => members,
            none if none.is_empty() => "Will add: none".to_owned(),
            members => format!("Will add: {members}"),
        }
    }
}

pub fn grouped_number(number: impl ToString) -> String {
    let text = number.to_string();
    let digits = text.trim_start_matches('-');
    let mut out = String::from(if digits.len() < text.len() { "−" } else { "" });
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub struct FightAfter<'a> {
    pub side: &'a str,
    pub members: &'a str,
    pub worth: &'a str,
}

impl FightAfter<'_> {
    pub fn facts(&self) -> String {
        let mut facts = vec![self.side, self.members, self.worth];
        facts.retain(|words| !words.is_empty());
        facts.join(" · ")
    }
}

pub fn change_preview(row: &Row) -> String {
    let numbers = |text: &str| {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(|c: char| c.is_ascii_digit() || c == '-') {
            let number = &rest[at..];
            let digits = number[1..].find(|c: char| !c.is_ascii_digit());
            let end = digits.map_or(number.len(), |digits| digits + 1);
            out += &rest[..at];
            out += &grouped_number(&number[..end]);
            rest = &number[end..];
        }
        out + rest
    };
    let base = match row.label {
        "Speed" => row.base.trim().trim_end_matches('.'),
        _ => &row.base,
    };
    let place = match (row.by_hand, row.in_rolls) {
        (true, _) => " · add by hand",
        (_, true) => " · in Splat’s rolls",
        _ => "",
    };
    format!("{} → {}{place}", numbers(base), numbers(&row.changed))
}

pub fn calendar_date(seconds: u64) -> String {
    let at = jiff::Timestamp::from_second(seconds as i64).unwrap_or_default();
    at.strftime("%Y-%m-%d").to_string()
}

impl outcome::Fault for MemberFault {
    fn severity(&self) -> outcome::Severity {
        match self.tone() {
            Tone::Error => outcome::Severity::CannotRead,
            _ => outcome::Severity::NeedsFixing,
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a member fault’s words are the loader’s, with the DM’s names in them"
    )]
    fn cause(&self) -> outcome::Sentence {
        outcome::Sentence::outside(self.text.as_str())
            .unwrap_or(crate::sentence!("This member cannot join."))
    }
}
