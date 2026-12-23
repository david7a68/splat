//! The names of rules in printed text. The books name a rule and do not link it.
use super::{ContentIndex, NoteFile};
use splat_campaign::encounter_run::effect::CONDITIONS;
use std::ops::Range;

/// What the glossary adds to a name: `Prone [Condition]`.
const TAGS: [&str; 5] = ["", " [condition]", " [action]", " [hazard]", " [attitude]"];

impl ContentIndex {
    /// The rules that `text` names, each with the target of its link: a condition with its capital
    /// letter, and the names after `See also`. The rule of `from` does not link to itself.
    pub fn rule_links(&self, text: &str, from: Option<&NoteFile>) -> Vec<(Range<usize>, String)> {
        let own = from.and_then(|file| self.position(file.id()));
        let own = own.map(|at| self.items[at].lower.as_str());
        let mut found: Vec<(Range<usize>, String)> = Vec::new();
        for (_, name) in CONDITIONS {
            let ends = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
            let mut places = text
                .match_indices(name)
                .map(|(at, _)| at..at + name.len())
                .filter(|at| ends(text[..at.start].chars().next_back()))
                .filter(|at| ends(text[at.end..].chars().next()))
                .peekable();
            if places.peek().is_none() {
                continue;
            }
            let rule = self.condition_rule(name);
            let rule = rule.filter(|&at| own != Some(&self.items[at].lower));
            if let Some(target) = rule.map(|at| self.target_of(at)) {
                found.extend(places.map(|at| (at, target.clone())));
            }
        }
        if let Some(mut start) = text.find("See also ") {
            while let Some((skipped, quoted)) = text[start..].split_once('“') {
                let Some((words, _)) = quoted.split_once('”') else {
                    break;
                };
                let from = start + skipped.len() + '“'.len_utf8();
                start = from + words.len() + '”'.len_utf8();
                let name = words.trim_end_matches(['.', ',']);
                if let Some(at) = self.printed_rule(name) {
                    found.push((from..from + name.len(), self.target_of(at)));
                }
            }
        }
        found.sort_by_key(|(at, _)| at.start);
        found.dedup_by(|next, kept| next.0.start < kept.0.end);
        found
    }

    /// The rule of the installed books with this name. A campaign note is never one.
    fn printed_rule(&self, name: &str) -> Option<usize> {
        let lower = name.to_lowercase();
        TAGS.iter().find_map(|tag| {
            let titled = format!("{lower}{tag}");
            let mut rules = self.titled(&titled);
            rules.find(|&at| !self.items[at].is_private() && self.items[at].entry.kind == "rule")
        })
    }

    /// What a link to this item has between its brackets.
    fn target_of(&self, at: usize) -> String {
        let link = self.link_to(at);
        let words = link.trim_start_matches("[[").split(['|', ']']).next();
        words.unwrap_or_default().to_owned()
    }
}
