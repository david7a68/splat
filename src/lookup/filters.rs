//! Lookup, World and Add note share one query. The field keeps the DM's words
//! exactly. Each filter knows its own span so editing one leaves the others alone.

use super::ContentIndex;
use crate::library::presentation::Section;
use splat_content::matching::choices::{self, ChoiceRow};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    In,
    Type,
    Mentions,
}

impl Op {
    pub const ALL: [Self; 3] = [Self::In, Self::Type, Self::Mentions];

    pub fn prefix(self) -> &'static str {
        match self {
            Self::In => "in:",
            Self::Type => "type:",
            Self::Mentions => "mentions:",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::In => "In place",
            Self::Type => "Type",
            Self::Mentions => "Mentions",
        }
    }
}

/// What a result of Lookup is. `type:` takes it, and the line under the results counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Entry(Section),
    Session,
    Event,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Entry(Section::Creatures),
        Self::Entry(Section::Spells),
        Self::Entry(Section::Items),
        Self::Entry(Section::Characters),
        Self::Entry(Section::Rules),
        Self::Entry(Section::Glossary),
        Self::Entry(Section::Encounters),
        Self::Entry(Section::World),
        Self::Entry(Section::Other),
        Self::Session,
        Self::Event,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Entry(section) => section.label(),
            Self::Session => "Sessions",
            Self::Event => "Events",
        }
    }

    /// The kind that these words name: `creatures`, `creature` or `monster`.
    pub fn named(words: &str) -> Option<Self> {
        let words = words.trim().to_lowercase();
        if words.strip_suffix('s').unwrap_or(&words) == "monster" {
            return Some(Self::Entry(Section::Creatures));
        }
        Self::ALL.into_iter().find(|kind| {
            let label = kind.label().to_lowercase();
            label == words || label.strip_suffix('s') == Some(&*words)
        })
    }

    /// The search that finds only this kind.
    pub fn only(self, search: &str) -> String {
        let mut words = Op::Type.prefix().to_owned();
        let label = self.label().to_lowercase();
        match label.contains(' ') {
            true => words += &format!("\"{label}\""),
            false => words += &label,
        }
        format!("{words} {}", search.trim_start())
    }

    /// The search without each `type:` that names a kind, and those kinds.
    pub fn taken(search: &str) -> (String, Vec<Self>) {
        let named = |clause: &Clause| {
            Self::named(&clause.value).filter(|_| clause.op == Op::Type && clause.complete())
        };
        let mut filters = Query::parse(search).filters;
        filters.retain(|clause| named(clause).is_some());
        let kinds = filters.iter().filter_map(named).collect();
        (omit(search, &filters), kinds)
    }
}

#[derive(Debug)]
pub struct Clause {
    pub op: Op,
    pub value: String,
    span: Range<usize>,
    closed: bool,
}

impl Clause {
    pub fn label(&self) -> String {
        format!("{}{}", self.op.prefix(), self.value)
    }

    pub fn complete(&self) -> bool {
        self.closed && !self.value.trim().is_empty()
    }
}

#[derive(Debug)]
pub struct Query {
    raw: String,
    pub text: String,
    pub filters: Vec<Clause>,
}

impl Query {
    pub fn parse(raw: &str) -> Self {
        let mut filters = Vec::new();
        let mut rest = raw.trim_start();
        while !rest.is_empty() {
            let start = raw.len() - rest.len();
            if let Some(op) = Op::ALL.into_iter().find(|op| {
                rest.get(..op.prefix().len())
                    .is_some_and(|part| part.eq_ignore_ascii_case(op.prefix()))
            }) {
                let (value, after, closed) = read_value(&rest[op.prefix().len()..]);
                rest = after;
                filters.push(Clause {
                    op,
                    value,
                    span: start..raw.len() - rest.len(),
                    closed,
                });
            } else {
                rest = &rest[word_end(rest)..];
            }
            rest = rest.trim_start();
        }
        Self {
            raw: raw.to_owned(),
            text: omit(raw, &filters),
            filters,
        }
    }

    pub fn filtered(&self) -> bool {
        !self.filters.is_empty()
    }

    pub fn suggesting(&self) -> Option<usize> {
        self.filters
            .last()
            .filter(|f| f.span.end == self.raw.len())
            .map(|_| self.filters.len() - 1)
    }

    pub fn without(&self, position: usize) -> String {
        omit(&self.raw, std::slice::from_ref(&self.filters[position]))
    }

    pub fn adding(&self, op: Op) -> String {
        let mut words = match self.suggesting() {
            Some(at) if self.filters[at].value.trim().is_empty() => self.without(at),
            Some(at) if !self.filters[at].closed => self.complete(at, &self.filters[at].value),
            _ => self.raw.clone(),
        };
        if !words.is_empty() && !words.ends_with(char::is_whitespace) {
            words.push(' ');
        }
        words.push_str(op.prefix());
        words.push('"');
        words
    }

    pub fn complete(&self, position: usize, value: &str) -> String {
        let clause = &self.filters[position];
        let start = clause.span.start + clause.op.prefix().len();
        let mut words = self.raw.clone();
        if value.contains(char::is_whitespace)
            || value.contains(['"', '\\', '/'])
            || value.ends_with(".md")
        {
            let quoted = value.replace('\\', "\\\\").replace('"', "\\\"");
            words.replace_range(start..clause.span.end, &format!("\"{quoted}\""));
        } else {
            words.replace_range(start..clause.span.end, value);
        }
        if clause.span.end == self.raw.len() {
            words.push(' ');
        }
        words
    }
}

fn word_end(words: &str) -> usize {
    words.find(char::is_whitespace).unwrap_or(words.len())
}

fn read_value(words: &str) -> (String, &str, bool) {
    let Some(quoted) = words.strip_prefix('"') else {
        let (value, rest) = words.split_at(word_end(words));
        return (value.to_owned(), rest, true);
    };
    let mut value = String::new();
    let mut chars = quoted.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                let rest = chars.as_str();
                let extra = word_end(rest);
                return (value, &rest[extra..], extra == 0);
            }
            '\\' if chars.as_str().starts_with(['\\', '"']) => value.push(chars.next().unwrap()),
            _ => value.push(ch),
        }
    }
    (value, "", false)
}

fn omit(raw: &str, clauses: &[Clause]) -> String {
    let mut text = String::new();
    let mut start = 0;
    for clause in clauses {
        text.push_str(&raw[start..clause.span.start]);
        start = raw.len() - raw[clause.span.end..].trim_start().len();
    }
    if start == raw.len() {
        text.truncate(text.trim_end().len());
    } else {
        text.push_str(&raw[start..]);
    }
    text
}

/// Place and type choices have their own groups. Mentions include every
/// World note and keep the same natural name order as the World list.
pub enum Found {
    Places(choices::Found),
    Types(choices::Found),
    Mentions(super::WorldRows),
}

impl Found {
    pub fn len(&self) -> usize {
        match self {
            Self::Places(found) | Self::Types(found) => found.len(),
            Self::Mentions(rows) => rows.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn position(&self, index: &ContentIndex, key: usize) -> Option<usize> {
        match self {
            Self::Places(found) => index.world_lists.in_filter.position(found, &key),
            Self::Types(found) => index.filter_types().position(found, &key),
            Self::Mentions(rows) => rows.row_of(index, key),
        }
    }

    pub(super) fn rows(&self, index: &ContentIndex, range: Range<usize>) -> Vec<ChoiceRow<usize>> {
        match self {
            Self::Places(found) => index.world_lists.in_filter.rows(found, range),
            Self::Types(found) => index.filter_types().rows(found, range),
            Self::Mentions(rows) => range
                .filter_map(|row| {
                    let (key, _) = rows.get(row)?;
                    let words = super::WorldLists::label(index, key);
                    Some(ChoiceRow {
                        key,
                        words,
                        detail: None,
                    })
                })
                .collect(),
        }
    }
}

pub struct Suggestion {
    pub label: String,
    pub detail: Option<String>,
    pub value: String,
}

impl Op {
    pub fn rows(
        self,
        index: &ContentIndex,
        found: &Found,
        range: Range<usize>,
        words: &str,
    ) -> Vec<Suggestion> {
        let lower = words.trim().to_lowercase();
        found
            .rows(index, range)
            .into_iter()
            .map(|row| self.choice(index, row, &lower))
            .collect()
    }

    fn choice(self, index: &ContentIndex, row: ChoiceRow<usize>, lower: &str) -> Suggestion {
        let key = row.key;
        if self == Self::Type {
            return Suggestion {
                label: row.words.clone(),
                detail: None,
                value: row.words,
            };
        }
        let entry = &index.items[key].entry;
        let unique_name = index.filter_target(self, &entry.name) == Some(key);
        let mut label = entry.name.clone();
        let mut show_path = true;
        if !label.to_lowercase().contains(lower)
            && let Some(alias) = crate::world::aliases(entry)
                .into_iter()
                .find(|name| name.to_lowercase().contains(lower))
        {
            label = format!("{alias} → {label}");
            show_path = !unique_name || index.filter_target(self, alias) != Some(key);
        }
        let value = if unique_name {
            entry.name.clone()
        } else {
            entry.path.clone()
        };
        Suggestion {
            label,
            detail: show_path.then(|| entry.path.clone()),
            value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_filter_accepts_a_quoted_path() {
        let words = Query::parse("reliquary").adding(Op::In);
        let empty = Query::parse(&words);
        let partial = Query::parse(&format!("{words}Old Quay"));
        let path = r#"North/Old "Quay".md"#;
        let picked = partial.complete(0, path);
        let done = Query::parse(&picked);
        assert!(
            empty.adding(Op::Type) == r#"reliquary type:""#
                && partial.adding(Op::Type) == r#"reliquary in:"Old Quay" type:""#,
            "changing filters skips an empty choice and keeps a partially typed name"
        );
        assert!(
            empty.filtered()
                && !empty.filters[0].complete()
                && partial.suggesting() == Some(0)
                && partial.filters[0].value == "Old Quay"
                && !partial.filters[0].complete()
                && picked == r#"reliquary in:"North/Old \"Quay\".md" "#
                && done.filters[0].complete()
                && done.filters[0].value == path
                && done.suggesting().is_none(),
            "keep the partial name until selection, then round-trip a quoted path and resume typing"
        );
    }

    #[test]
    fn a_filter_edit_leaves_other_clauses_and_prose_intact() {
        for (value, written) in [
            ("Ära", "Ära"),
            ("Old Quay", r#""Old Quay""#),
            ("Ferry.md", r#""Ferry.md""#),
            ("North/Ferry", r#""North/Ferry""#),
            (r#"North/Old "Quay".md"#, r#""North/Old \"Quay\".md""#),
            (r"Quay\North", r#""Quay\\North""#),
        ] {
            for (gap, followed) in [(" ", false), ("  ", true), ("\t", false), ("\u{a0}", true)] {
                let prefix = format!("Dawn:{gap}Ära{gap}TYPE:npc");
                let tail = if followed {
                    format!("{gap}begin:here{gap}mentions:Venn")
                } else {
                    String::new()
                };
                let query = Query::parse(&format!("{prefix}{gap}MENTIONS:\"Old quay\"{tail}"));
                assert_eq!(query.without(1), format!("{prefix}{tail}"));
                let end = if followed { tail.as_str() } else { " " };
                let completed = query.complete(1, value);
                assert_eq!(completed, format!("{prefix}{gap}MENTIONS:{written}{end}"));
                let parsed = Query::parse(&completed);
                let expected = if followed {
                    format!("Dawn:{gap}Ära{gap}begin:here")
                } else {
                    format!("Dawn:{gap}Ära")
                };
                assert_eq!(parsed.text, expected);
                let clause = &parsed.filters[1];
                assert_eq!(
                    (clause.op, clause.value.as_str(), clause.complete()),
                    (Op::Mentions, value, true)
                );
            }
        }
    }
}
