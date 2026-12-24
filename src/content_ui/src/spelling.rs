//! Spelling, with the names and prose of the campaign and the words that the DM adds.
use pulldown_cmark::{Event, LinkType, Tag};
use splat_content::content::{Entry, formats, source_events};
use std::{ops::Range, sync::OnceLock};

use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

mod dictionary;
use dictionary::dictionary;

pub fn suggestions(word: &str) -> Vec<String> {
    dictionary().suggestions(word)
}

pub fn key(word: &str) -> String {
    let mut normalized = word.replace('’', "'");
    if normalized.is_ascii() {
        normalized.make_ascii_lowercase();
        normalized
    } else {
        normalized.to_lowercase()
    }
}

/// Words of the game that a dictionary does not have, or has with no plural.
const GAME: &str = "\
    aasimar ac aoe artificer battlemap beholder bladesinger callout cantrip cha cp crit \
    darkvision dc demiplane dex dm dragonborn drow elemental ep feywild firbolg githyanki \
    githzerai gm gnoll greataxe greatsword handaxe hexcrawl homebrew homebrewed hp illithid \
    kenku lich loremaster medusa metagame metagaming minis multiclass multiclassing npc \
    oneshot owlbear ranger reroll rpg shadowfell spellbook spellcaster spellcasting \
    statblock str tabaxi tiefling ttrpg underdark warforged wikilink worldbuilding xp";

/// A known word, its possessive, or the plural of a word of the game or of a name.
pub fn accepted(word: &str, extra: impl Fn(&str) -> bool) -> bool {
    let lower = key(word);
    let game = |word: &str| GAME.split(' ').any(|game| game == word);
    let known = |word: &str| game(word) || extra(word);
    let one = lower.strip_suffix("'s").unwrap_or(&lower);
    let plural = || {
        let hisses = |one: &str| ["s", "x", "ch", "sh"].iter().any(|end| one.ends_with(end));
        let long = one.strip_suffix("es").filter(|one| hisses(one));
        let short = one.strip_suffix('s').filter(|one| !hisses(one));
        // The dictionary has the plurals of its own words: `thes` is no word.
        let has = |one: &str| game(one) || (extra(one) && !dictionary().check(one, one));
        long.is_some_and(has) || short.is_some_and(has)
    };
    known(&lower) || known(one) || dictionary().check(word, &lower) || plural()
}

/// For these links the displayed words are also the destination.
pub fn destination(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. })
        if matches!(link_type, LinkType::WikiLink { has_pothole: false } | LinkType::Autolink | LinkType::Email))
}

/// A character that goes on with a word.
pub fn in_word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '’' | '\'' | '_')
        || (!c.is_ascii() && c.general_category_group() == GeneralCategoryGroup::Mark)
}

pub fn words(text: &str, mut each: impl FnMut(Range<usize>, &str)) {
    for part in text.split_whitespace() {
        let part = part.split_once("](").map_or(part, |(label, _)| label);
        if part.contains("://") || part.contains('@') || part.starts_with("www.") {
            continue;
        }
        for word in part.split(|c| !in_word(c)) {
            let word = word.trim_matches(['’', '\'']);
            if (2..=64).contains(&word.len())
                && word
                    .chars()
                    .all(|c| c.is_alphabetic() || matches!(c, '’' | '\''))
            {
                let at = word.as_ptr() as usize - text.as_ptr() as usize;
                each(at..at + word.len(), word);
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct Vocabulary(imbl::HashMap<String, usize>);

impl Vocabulary {
    pub fn contains(&self, word: &str) -> bool {
        self.0.contains_key(word)
    }

    pub(crate) fn builtin<'a>(entries: impl Iterator<Item = &'a Entry>) -> Self {
        static BUILTIN: OnceLock<Vocabulary> = OnceLock::new();
        BUILTIN
            .get_or_init(|| {
                dictionary();
                let mut words = Vocabulary::default();
                for entry in entries {
                    words.change(entry, true, true);
                }
                words
            })
            .clone()
    }

    /// The words of `text` become known, or go again.
    pub(crate) fn take(&mut self, text: &str, add: bool) {
        words(text, |_, word| {
            let word = key(word);
            if add {
                *self.0.entry(word).or_default() += 1;
            } else if let Some(count) = self.0.get_mut(&word) {
                *count -= 1;
                if *count == 0 {
                    self.0.remove(&word);
                }
            }
        })
    }

    pub(crate) fn change(&mut self, entry: &Entry, package: bool, add: bool) {
        let mut take = |text: &str| self.take(text, add);
        take(&entry.name);
        for alias in formats::aliases(entry) {
            take(alias);
        }
        if package {
            let mut skip_to = 0;
            for (event, range) in source_events(&entry.body) {
                if destination(&event) || matches!(event, Event::Start(Tag::CodeBlock(_))) {
                    skip_to = range.end;
                } else if range.start >= skip_to
                    && let Event::Text(text) = event
                {
                    take(&text);
                }
            }
        }
    }
}

use crate::world::Stamp;
use splat_campaign::file_batch::{self, FileAct};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub struct File {
    path: PathBuf,
    stamp: Option<Stamp>,
    read: Result<Option<String>, String>,
    words: HashSet<String>,
    undo: Option<(String, FileAct<Option<String>, String>)>,
}

pub const FILE: &str = "Campaign words.txt";

impl File {
    pub fn open(root: &Path) -> Self {
        let path = root.join(FILE);
        let stamp = Stamp::of(&path);
        let read = match std::fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(splat_content::file_fault::on_read(&path)(error)),
        };
        let mut file = Self {
            path,
            stamp,
            read,
            words: HashSet::new(),
            undo: None,
        };
        file.index();
        file
    }

    fn index(&mut self) {
        let text = self.read.as_ref().ok().and_then(Option::as_deref);
        let lines = text.unwrap_or_default().trim_start_matches('\u{feff}');
        self.words = lines.lines().map(|line| key(line.trim())).collect();
    }

    pub fn contains(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    pub fn error(&self) -> Option<&str> {
        self.read.as_ref().err().map(String::as_str)
    }

    pub fn added(&self) -> Option<&str> {
        self.undo.as_ref().map(|(word, _)| word.as_str())
    }

    pub fn follow(&mut self, root: &Path) -> bool {
        if self.stamp == Stamp::of(&self.path)
            && (self.stamp.is_some() || matches!(self.read, Ok(None)))
        {
            return false;
        }
        let next = Self::open(root);
        if self.read == next.read {
            self.stamp = next.stamp;
            return false;
        }
        *self = next;
        true
    }

    pub fn change(&mut self, add: Option<&str>) -> Option<String> {
        let before = match &self.read {
            Ok(text) => text.clone(),
            Err(problem) => return Some(problem.clone()),
        };
        let changed = match add {
            Some(word) if self.contains(&key(word)) => return None,
            Some(word) => {
                let text = before.as_deref().unwrap_or_default();
                let ended = text.is_empty() || text.ends_with('\n');
                let gap = if ended { "" } else { "\n" };
                let change = file_batch::Change {
                    path: self.path.clone(),
                    after: format!("{text}{gap}{word}\n"),
                    before,
                };
                FileAct::write(vec![change]).map(|act| {
                    let after = act.files()[0].after.clone();
                    (Some(after), Some((word.to_owned(), act)))
                })
            }
            None => {
                let act = &self.undo.as_ref()?.1;
                act.undo().map(|()| (act.files()[0].before.clone(), None))
            }
        };
        self.stamp = None;
        match changed {
            Ok((words, undo)) => {
                (self.read, self.undo) = (Ok(words), undo);
                self.index();
                None
            }
            Err(reason) => Some(reason),
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "outside changes of the file")]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn dictionary_and_campaign_words() {
        assert!(accepted("bridge", |_| false) && !accepted("brdge", |_| false));
        assert!(suggestions("brdge").iter().any(|s| s == "bridge"));
        // Words of the game, and the forms of a name. A word of a book is known, its `s` is not.
        let book = |word: &str| ["zyrrith", "the", "bridge"].contains(&word);
        for known in [
            "DM",
            "NPCs",
            "DCs",
            "githyanki",
            "statblocks",
            "liches",
            "greataxes",
            "Zyrriths",
            "Zyrrith’s",
        ] {
            assert!(accepted(known, book), "{known}");
        }
        for wrong in ["thes", "bridgs", "Zyrrit", "dmm", "lichs", "statblockes"] {
            assert!(!accepted(wrong, book), "{wrong}");
        }
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        let mut file = File::open(root.path());
        assert_eq!(file.change(Some("Zyrrith")), None);
        assert!(accepted("Zyrrith’s", |s| file.contains(s)));
        let away = root.path().join("away");
        fs::rename(&path, &away).unwrap();
        let refused = file.change(None).unwrap();
        assert!(refused.starts_with("Splat cannot find Campaign words.txt."));
        assert_eq!(file.added(), Some("Zyrrith"), "its Undo waits");
        fs::rename(&away, &path).unwrap();
        assert!(file.change(None).is_none() && !path.exists());
        let old = "\u{feff}Thraxx\r\nBelvar";
        fs::write(&path, old).unwrap();
        assert!(file.follow(root.path()) && file.contains("thraxx"));
        assert_eq!(file.change(Some("Zyrrith")), None);
        assert_eq!(file.change(None), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        // Words from a sync stay, and end the Undo.
        assert_eq!(file.change(Some("Zyrrith")), None);
        fs::write(&path, "Sync").unwrap();
        assert!(file.change(None).is_some() && file.change(Some("Elvar")).is_some());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Sync");
        assert!(file.follow(root.path()) && file.added().is_none() && !file.contains("zyrrith"));
    }
}
