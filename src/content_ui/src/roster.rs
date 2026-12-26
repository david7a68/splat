//! An encounter's groups with their members, and the words that describe them.
pub use crate::design::grouped_number;
use crate::design::{self, Tone};
use splat::content::{
    Entry,
    overrides::{Base, Overrides, Resolved, Row},
    sides::{Role, Sides},
};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct GroupMember {
    pub entry: Arc<Entry>,
    pub count: u64,
    pub overrides: Overrides,
}

pub fn creature_xp(entry: &Entry) -> Option<u64> {
    crate::library::presentation::challenge_text(entry).and_then(splat::content::challenge::xp)
}

/// Only members who can join and fight the party contribute to difficulty.
#[derive(Clone, Copy, Default)]
pub struct GroupXp {
    known: u64,
    missing: bool,
}

impl GroupXp {
    pub fn add(&mut self, role: Role, entry: Option<&Entry>, count: u64) {
        if role == Role::Foe {
            match entry.and_then(creature_xp) {
                Some(each) => self.known = self.known.saturating_add(each.saturating_mul(count)),
                None => self.missing = true,
            }
        }
    }

    pub fn total(self) -> Option<u64> {
        (!self.missing).then_some(self.known)
    }

    pub fn minimum(self) -> u64 {
        self.known
    }

    pub fn label(self) -> String {
        match self.total() {
            Some(xp) => format!("XP {}", grouped_number(xp)),
            None if self.known == 0 => "XP not known".to_owned(),
            None => format!("XP {} + unknown", grouped_number(self.known)),
        }
    }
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
    pub unavailable: u64,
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
        let members = self.warnings.iter().map(|fault| fault.text.lines().count());
        let problem = self.problem.as_deref().unwrap_or_default();
        problem.lines().skip(members.sum()).collect()
    }

    pub fn leader(&self) -> Option<Resolved> {
        let member = self.members.first()?;
        let base = Base::of(&member.entry, &self.side);
        member.overrides.resolve(&base).ok()
    }

    pub fn facts(&self) -> String {
        design::joined([design::reader::human_label(&self.side), self.count_label()])
    }

    pub fn members_in<'a>(
        &'a self,
        sides: &'a Sides,
    ) -> impl Iterator<Item = (&'a GroupMember, Role)> {
        self.members.iter().map(|member| {
            let side = member.overrides.side.as_deref().unwrap_or(&self.side);
            (member, sides.joining(side, &self.sides))
        })
    }

    pub fn xp_in(&self, sides: &Sides) -> GroupXp {
        let mut xp = GroupXp::default();
        for (member, role) in self.members_in(sides) {
            xp.add(role, Some(&member.entry), member.count);
        }
        xp
    }

    pub fn changed(&self) -> bool {
        let mut members = self.members.iter();
        members.any(|member| member.overrides.changes_creature())
    }

    pub fn heading(&self, xp: GroupXp) -> String {
        if self.joinable_count() == 0 && self.unavailable > 0 {
            return self.facts();
        }
        let mut words = design::joined([self.facts(), xp.label()]);
        if self.changed() {
            words += &format!(" · {}\u{a0}Changed", design::icons::CHANGED);
        }
        if self
            .members
            .iter()
            .any(|member| member.overrides.loot.is_some())
        {
            words += " · Loot";
        }
        words
    }

    pub fn summary(&self) -> String {
        let members = self.member_summary();
        let heading = self.heading(self.xp_in(&self.sides));
        let nobody = self.joinable_count() == 0 && self.unavailable > 0;
        if nobody || members.is_empty() {
            return heading;
        }
        format!("{heading} · {members}")
    }

    pub fn joinable_count(&self) -> u64 {
        self.members.iter().map(|member| member.count).sum()
    }

    pub fn count_label(&self) -> String {
        let all = self.joinable_count().saturating_add(self.unavailable);
        if self.warnings.is_empty() {
            design::count(all as usize, "member", "members")
        } else {
            format!("{} of {all} can join", self.joinable_count())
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

pub fn change_preview(row: &Row) -> String {
    let shown = |text: &str| {
        if ["Name", "Side", "Starting conditions", "Note"].contains(&row.label) {
            return text.to_owned();
        }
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
    if base == row.changed
        && matches!(
            row.label,
            "Maximum HP" | "AC" | "Speed" | "Initiative bonus"
        )
    {
        return format!("Fixed at {}{place}", shown(base));
    }
    format!("{} → {}{place}", shown(base), shown(&row.changed))
}

pub fn calendar_date(seconds: u64) -> String {
    let at = jiff::Timestamp::from_second(seconds as i64).unwrap_or_default();
    at.strftime("%Y-%m-%d").to_string()
}
