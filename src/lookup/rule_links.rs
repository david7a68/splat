//! The names of rules in printed text. The books name a rule and do not link it.
use super::{ContentIndex, Folder, NoteFile};
use splat_content::{combat::CONDITIONS, content::links::Inside};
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
        if let Some(at) = text.find("See also ") {
            let mut start = at;
            let mut chapter: Option<&str> = None;
            while let Some((skipped, quoted)) = text[start..].split_once('“') {
                let Some((words, _)) = quoted.split_once('”') else {
                    break;
                };
                // `“Playing the Game” (“Combat”)`: a name in parentheses is in the chapter before.
                let section = match skipped.rfind(['(', ')']) {
                    Some(at) => skipped[at..].starts_with('('),
                    None => chapter.is_some(),
                };
                let at = start + skipped.len() + '“'.len_utf8();
                start = at + words.len() + '”'.len_utf8();
                let name = words.trim_end_matches(['.', ',']);
                let rule = match chapter.filter(|_| section) {
                    Some(chapter) => self.section_rule(chapter, name, from),
                    None => self.printed_rule(name, from),
                };
                if let Some(rule) = rule {
                    found.push((at..at + name.len(), self.target_of(rule)));
                }
                if !section {
                    chapter = text[start..].starts_with(" (").then_some(name);
                }
            }
        }
        found.sort_by_key(|(at, _)| at.start);
        found.dedup_by(|next, kept| next.0.start < kept.0.end);
        found
    }

    /// The rules of the installed books with this name: those of the book of `from`, else the
    /// built-in ones, else all. A campaign note is never one.
    fn printed_rules(&self, titled: &str, from: Option<&NoteFile>) -> Vec<usize> {
        let mut rules: Vec<usize> = self.titled(titled).collect();
        rules.retain(|&at| !self.items[at].is_private() && self.items[at].entry.kind == "rule");
        let own = from.and_then(|file| self.at_file(file.id(), file.path()));
        let books = own.map(|at| self.items[at].folder).into_iter();
        for book in books.chain([Folder::Builtin]) {
            if rules.iter().any(|&at| self.items[at].folder == book) {
                rules.retain(|&at| self.items[at].folder == book);
                break;
            }
        }
        rules
    }

    /// The rule that a name alone means: the glossary's, else the only rule with this name.
    fn printed_rule(&self, name: &str, from: Option<&NoteFile>) -> Option<usize> {
        let lower = name.to_lowercase();
        let tagged = |tag| self.printed_rules(&format!("{lower}{tag}"), from);
        let rules: Vec<usize> = TAGS.into_iter().flat_map(tagged).collect();
        let glossary = rules.iter().copied().filter(|&at| self.page(at).is_none());
        only(glossary).or_else(|| only(rules.iter().copied()))
    }

    /// The rule of a section: the first one with this name from the start of its chapter. Two
    /// chapters can have one name. Then the section must be the same rule for each.
    fn section_rule(&self, chapter: &str, name: &str, from: Option<&NoteFile>) -> Option<usize> {
        let paged = |name: &str| -> Vec<(u32, usize)> {
            let rules = self.printed_rules(&name.to_lowercase(), from).into_iter();
            rules.filter_map(|at| Some((self.page(at)?, at))).collect()
        };
        let sections = paged(name);
        let mut chapters = paged(chapter).into_iter().map(|(start, _)| {
            let after = sections.iter().filter(|(page, _)| *page >= start);
            let first = after.clone().map(|(page, _)| *page).min()?;
            only(after.filter(|(page, _)| *page == first).map(|(_, at)| *at))
        });
        let Some(first) = chapters.next() else {
            return only(sections.iter().map(|(_, at)| *at));
        };
        first.filter(|_| chapters.all(|rule| rule == first))
    }

    /// The page of a rule in the chapters of a book. The glossary's rules have none.
    fn page(&self, at: usize) -> Option<u32> {
        let origin = self.items[at].entry.fields.get("splat_origin")?;
        let origin = origin.get("key")?.as_str()?;
        origin.split_once("/pages/")?.1.parse().ok()
    }

    /// What a link to this item has between its brackets.
    fn target_of(&self, at: usize) -> String {
        let link = self.link_to(at);
        let words = Inside::whole(&link).map(|link| link.target);
        words.unwrap_or_default().to_owned()
    }
}

/// The one item. None when two stay possible.
fn only(mut items: impl Iterator<Item = usize>) -> Option<usize> {
    let first = items.next()?;
    items.all(|other| other == first).then_some(first)
}
