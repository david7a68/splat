//! The computer’s dictionary is shared. Names and package prose belong to each
//! content snapshot. A body patch changes the counts of just that file's words.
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

pub fn accepted(word: &str, extra: impl Fn(&str) -> bool) -> bool {
    let lower = key(word);
    extra(&lower) || lower.strip_suffix("'s").is_some_and(extra) || dictionary().check(word, &lower)
}

/// For these links the displayed words are also the destination. Replacing a
/// word there would silently retarget the link. A separate label is prose.
pub fn destination(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. })
        if matches!(link_type, LinkType::WikiLink { has_pothole: false } | LinkType::Autolink | LinkType::Email))
}

// Keep offsets in the original UTF-8. Skip identifiers, dice, addresses and URLs.
// Limit work on pasted data and never ask for suggestions on a whole unbroken line.
pub fn words(text: &str, mut each: impl FnMut(Range<usize>, &str)) {
    for part in text.split_whitespace() {
        let part = part.split_once("](").map_or(part, |(label, _)| label);
        if part.contains("://") || part.contains('@') || part.starts_with("www.") {
            continue;
        }
        // Keep combining marks with their word. Skip the whole token below
        // rather than offering to replace just the letters before an accent.
        for word in part.split(|c: char| {
            !(c.is_alphanumeric()
                || matches!(c, '’' | '\'' | '_')
                || (!c.is_ascii() && c.general_category_group() == GeneralCategoryGroup::Mark))
        }) {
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

    /// Built-in reference text is immutable for the life of this binary. A load
    /// shares the persistent map and touches only branches with additional words.
    pub(crate) fn builtin<'a>(entries: impl Iterator<Item = &'a Entry>) -> Self {
        static BUILTIN: OnceLock<Vocabulary> = OnceLock::new();
        BUILTIN
            .get_or_init(|| {
                // Load the dictionary once on the same background load.
                dictionary();
                let mut words = Vocabulary::default();
                for entry in entries {
                    words.change(entry, true, true);
                }
                words
            })
            .clone()
    }

    pub(crate) fn change(&mut self, entry: &Entry, package: bool, add: bool) {
        let mut take = |text: &str| {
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
        };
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

    #[cfg(test)]
    pub(crate) fn sorted(&self) -> std::collections::BTreeMap<&String, &usize> {
        self.0.iter().collect()
    }
}

use crate::world::Stamp;
use splat_campaign::file_batch::{self, FileAct};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Only explicit additions are saved. Keep original bytes (including a BOM and CRLF)
/// so Undo can restore them, or remove a file we created.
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
        self.words.clear();
        if let Ok(Some(text)) = &self.read {
            self.words.extend(
                text.trim_start_matches('\u{feff}')
                    .lines()
                    .map(|line| key(line.trim())),
            );
        }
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

    /// None takes back the last addition. Return any refusal or sync warning for display.
    pub fn change(&mut self, add: Option<&str>) -> Option<String> {
        let before = match &self.read {
            Ok(text) => text,
            Err(problem) => return Some(problem.clone()),
        };
        let problem = if let Some(word) = add {
            if self.contains(&key(word)) {
                return None;
            }
            let mut text = before.clone().unwrap_or_default();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(word);
            text.push('\n');
            let change = file_batch::Change {
                path: self.path.clone(),
                before: before.clone(),
                after: text.clone(),
            };
            match FileAct::write_with(vec![change], |_| file_batch::Action::Write) {
                Ok(act) => {
                    let warning = act.warning().map(str::to_owned);
                    self.undo = Some((word.to_owned(), act));
                    self.read = Ok(Some(text));
                    self.index();
                    warning
                }
                Err(reason) => Some(reason),
            }
        } else {
            let (_, act) = self.undo.as_ref()?;
            match act.undo() {
                Ok(warning) => {
                    self.read = Ok(act.files()[0].before.clone());
                    self.undo = None;
                    self.index();
                    warning
                }
                Err(reason) => Some(reason),
            }
        };
        // A sync can already have replaced a successful write. Check it on the next poll.
        self.stamp = None;
        problem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_batch::Written;

    #[test]
    fn dictionary_and_campaign_words() {
        assert!(accepted("bridge", |_| false));
        assert!(!accepted("brdge", |_| false));
        assert!(suggestions("brdge").iter().any(|s| s == "bridge"));
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        let mut file = File::open(root.path());
        assert_eq!(file.change(Some("Zyrrith")), None);
        assert!(accepted("Zyrrith’s", |s| file.contains(s)));
        let saved = std::fs::read(&path).unwrap();
        let Written::Done(removed) = file_batch::remove_read(&path, &saved) else {
            panic!("remove the test dictionary")
        };
        assert!(
            file.change(None)
                .is_some_and(|words| words.starts_with("Splat cannot find Campaign words.txt."))
                && file.added() == Some("Zyrrith"),
            "A missing dictionary refuses Undo with its file name"
        );
        let Written::Done(()) = file_batch::write(&path, None, &removed.into_undo()) else {
            panic!("restore the test dictionary")
        };
        assert_eq!(file.change(None), None);
        assert!(!path.exists());
        let old = "\u{feff}Thraxx\r\nBelvar";
        assert!(matches!(
            file_batch::write(&path, None, old.as_bytes()),
            Written::Done(())
        ));
        assert!(file.follow(root.path()));
        assert!(file.contains("thraxx"));
        assert_eq!(file.change(Some("Zyrrith")), None);
        assert_eq!(file.change(None), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
        assert_eq!(file.change(Some("Zyrrith")), None);
        assert!(matches!(
            file_batch::write(
                &path,
                Some(std::fs::read(&path).unwrap().as_slice()),
                b"Sync"
            ),
            Written::Done(())
        ));
        assert!(file.change(None).is_some());
        assert!(file.change(Some("Elvar")).is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Sync");
        assert!(file.follow(root.path()));
        assert_eq!(file.added(), None);
        assert!(!file.contains("zyrrith"));
    }
}
