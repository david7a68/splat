//! Heading folds: the sections of a note the DM folded away while the note is open. One owner per
//! note (`NoteFolds`), which every view of that note asks, so Write and Read cannot disagree.
//! Nothing here is saved: a fold lives while its owner does.
//!
//! A section is keyed by its heading (`HeadingKey`: the heading line's words, and how many
//! headings with those words come before it), so an edit above it keeps its key. A fold holds
//! only while the section's body still has the bytes it had when the DM folded it: an edit, an
//! Undo or Redo, a paste or an outside change that touches the body opens it, so no path hides
//! words that changed. Every view finds the sections by one function (`heading_sections`).
use super::comments::comments;
use super::history::{BodyRevision, Change, Snapshot};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;

/// A heading's identity in its note: the hash of its line's words (marks and all, as written),
/// and how many earlier headings of the note have the same words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HeadingKey {
    pub title: u64,
    pub nth: u32,
}

/// A top-level heading and the section it heads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingSection {
    pub key: HeadingKey,
    /// 1 to 6.
    pub level: u8,
    /// The heading's own bytes (its line, or its two lines when underlined), without the line
    /// break after it.
    pub line: Range<usize>,
    /// The section's words under the heading: from the line after it to the next heading of
    /// its level or higher, or the note's end.
    pub body: Range<usize>,
}

fn hash_of(words: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    words.hash(&mut hasher);
    hasher.finish()
}

/// Every heading of `source` outside quotes, lists, code and comments, in order, with its
/// section: the one reading of a note's sections for every view. O(the words), for a change of
/// the words, never a frame.
pub fn heading_sections(source: &str) -> Vec<HeadingSection> {
    let hidden = comments(source);
    let mut depth = 0_usize;
    let mut found: Vec<(u8, Range<usize>)> = Vec::new();
    for (event, range) in super::parse(source) {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::FootnoteDefinition(_)) => {
                depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::FootnoteDefinition) => {
                depth = depth.saturating_sub(1);
            }
            Event::Start(Tag::Heading { level, .. })
                if depth == 0
                    && !hidden.iter().any(|comment| {
                        comment.start <= range.start && range.start < comment.end
                    }) =>
            {
                let line = source[range.clone()].trim_end_matches(['\n', '\r']).len();
                found.push((level as u8, range.start..range.start + line));
            }
            _ => {}
        }
    }
    let mut seen: HashMap<u64, u32> = HashMap::new();
    let mut sections: Vec<HeadingSection> = Vec::with_capacity(found.len());
    for (at, (level, line)) in found.iter().enumerate() {
        let title = hash_of(&source[line.clone()]);
        let nth = seen.entry(title).or_default();
        let key = HeadingKey { title, nth: *nth };
        *nth += 1;
        let end = found[at + 1..]
            .iter()
            .find(|(next, _)| next <= level)
            .map_or(source.len(), |(_, next)| next.start);
        let start = source[line.end..]
            .find('\n')
            .map_or(source.len(), |found| line.end + found + 1)
            .min(end);
        sections.push(HeadingSection {
            key,
            level: *level,
            line: line.clone(),
            body: start..end,
        });
    }
    sections
}

/// One folded section, where it is in the words at the owner's revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fold {
    pub key: HeadingKey,
    pub line: Range<usize>,
    pub body: Range<usize>,
    /// The hash of the body it hid: read only when the words come whole (`NoteFolds::follow`).
    hid: u64,
}

impl Fold {
    /// Whether a change of `change.at..change.at + change.old` touches the heading or the body:
    /// then the fold opens. A change that ends at the heading's start or starts at the body's
    /// end touches it too.
    fn touched(&self, change: Change) -> bool {
        change.at <= self.body.end && change.at + change.old >= self.line.start
    }

    /// Whether a caret or a selection end at byte `at` is inside the hidden body (at its end
    /// too, when that is the end of the words: nothing visible comes after it).
    fn hides(&self, at: usize, len: usize) -> bool {
        (self.body.start <= at && at < self.body.end) || (at == self.body.end && at == len)
    }

    /// Whether a selection of `range` (bytes of words `len` long) reaches into the hidden body:
    /// an end inside it (`hides`), or the range across some of it.
    pub fn holds(&self, range: Range<usize>, len: usize) -> bool {
        (range.start < self.body.end && self.body.start < range.end)
            || self.hides(range.start, len)
            || self.hides(range.end, len)
    }
}

/// The sections of one note the DM folded, each where it is in the words at revision `at`: the
/// one owner of a note's folds, which every view of the note asks. It follows the note's draft
/// (`follow`): through the draft's log, each change opens the folds it touches and moves the
/// others (a check over the folds, never over the words); words that come whole are read once,
/// and a fold holds only where its heading is found again with a body of the bytes it hid. So no
/// path hides words that changed. `revision` moves with each change of the folds, so a view
/// makes its blocks again only then; a quiet frame compares one revision.
#[derive(Clone, Debug, Default)]
pub struct NoteFolds {
    folds: Vec<Fold>,
    at: Option<BodyRevision>,
    revision: u64,
}

impl NoteFolds {
    /// Moves with each change of the folds.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The words' revision the folds are of.
    pub fn at(&self) -> Option<BodyRevision> {
        self.at
    }

    fn changed(&mut self) {
        self.revision += 1;
    }

    /// The folds follow the note to `now`: O(1) when they are of its words already; through its
    /// log, O(the changes × the folds); else the words whole, once (`heading_sections`).
    pub fn follow(&mut self, now: &Snapshot) {
        if self.at == Some(now.revision) {
            return;
        }
        let way = self.at.and_then(|at| now.since(at));
        let before = self.folds.len();
        match way {
            Some(way) => {
                for change in way.iter().flat_map(|logged| logged.changes.iter().copied()) {
                    self.folds.retain_mut(|fold| {
                        if fold.touched(change) {
                            return false;
                        }
                        if change.at + change.old < fold.line.start {
                            let moved = |at: usize| at + change.new - change.old;
                            fold.line = moved(fold.line.start)..moved(fold.line.end);
                            fold.body = moved(fold.body.start)..moved(fold.body.end);
                        }
                        true
                    });
                }
            }
            None if self.folds.is_empty() => {}
            None => {
                let sections = heading_sections(&now.words);
                self.folds.retain_mut(|fold| {
                    let Some(found) = sections.iter().find(|section| section.key == fold.key)
                    else {
                        return false;
                    };
                    if now.words.get(found.body.clone()).map(hash_of) != Some(fold.hid) {
                        return false;
                    }
                    fold.line = found.line.clone();
                    fold.body = found.body.clone();
                    true
                });
            }
        }
        if self.folds.len() != before {
            self.changed();
        }
        self.at = Some(now.revision);
    }

    /// The folded sections, in order, where they are in the words at `at`.
    pub fn folds(&self) -> &[Fold] {
        &self.folds
    }

    /// Whether the section headed by `key` is folded.
    pub fn is_folded(&self, key: HeadingKey) -> bool {
        self.folds.iter().any(|fold| fold.key == key)
    }

    /// The DM folds `section` of `words`, the note at revision `revision`. Nothing changes, and
    /// false, when the folds are of other words (a press drawn from older words), when the
    /// section has no words under its heading, or when it is folded already.
    pub fn fold(&mut self, revision: BodyRevision, words: &str, section: &HeadingSection) -> bool {
        if self.at != Some(revision) || self.is_folded(section.key) {
            return false;
        }
        let Some(body) = words.get(section.body.clone()) else {
            return false;
        };
        if body.trim().is_empty() {
            return false;
        }
        let at = self
            .folds
            .partition_point(|fold| fold.line.start < section.line.start);
        self.folds.insert(
            at,
            Fold {
                key: section.key,
                line: section.line.clone(),
                body: section.body.clone(),
                hid: hash_of(body),
            },
        );
        self.changed();
        true
    }

    /// The section headed by `key` opens.
    pub fn open(&mut self, key: HeadingKey) -> bool {
        let before = self.folds.len();
        self.folds.retain(|fold| fold.key != key);
        let opened = self.folds.len() != before;
        if opened {
            self.changed();
        }
        opened
    }

    /// The folds a view hides whose headings it draws (their line inside `window`), each not
    /// inside another one it hides. A fold whose heading the view does not draw hides nothing
    /// there: a view never hides words it gives no way to open.
    pub fn hidden(&self, window: Range<usize>) -> Vec<&Fold> {
        let mut hidden: Vec<&Fold> = Vec::new();
        let mut until = 0;
        for fold in &self.folds {
            let drawn = window.start <= fold.line.start && fold.line.end <= window.end;
            if fold.line.start < until || !drawn {
                continue;
            }
            until = fold.body.end;
            hidden.push(fold);
        }
        hidden
    }

    /// Every fold a view hides (`hidden`, for `window`) that a selection of `range` reaches
    /// (`Fold::holds`: a caret that entered, a selection across it, a jump's target) opens, and
    /// a fold inside it that it also reaches. `len`: the words' length. True when one did.
    pub fn open_at(&mut self, window: Range<usize>, range: Range<usize>, len: usize) -> bool {
        let mut opened = false;
        loop {
            let found = self
                .hidden(window.clone())
                .into_iter()
                .find(|fold| fold.holds(range.clone(), len))
                .map(|fold| fold.key);
            match found {
                Some(key) => opened |= self.open(key),
                None => return opened,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_editor::history::Versions;

    const NOTE: &str = "# Session\n\nIntro.\n\n## Clues\n\nA ford.\n\n### Detail\n\nRopes.\n\n\
                        ## Clues\n\nSecond.\n\n> ## Quoted\n\n%% ## Hidden %%\n\n## End\n";

    fn section<'a>(sections: &'a [HeadingSection], words: &str, nth: u32) -> &'a HeadingSection {
        sections
            .iter()
            .find(|section| section.key.title == hash_of(words) && section.key.nth == nth)
            .expect("the heading")
    }

    /// The sections are the top-level headings outside comments and quotes, each up to the next
    /// heading of its level or higher; two headings of one line are told apart by their count.
    #[test]
    fn a_note_has_its_sections_by_heading() {
        let sections = heading_sections(NOTE);
        let lines: Vec<&str> = sections.iter().map(|s| &NOTE[s.line.clone()]).collect();
        assert_eq!(
            lines,
            ["# Session", "## Clues", "### Detail", "## Clues", "## End"]
        );
        let first = section(&sections, "## Clues", 0);
        assert_eq!(
            &NOTE[first.body.clone()],
            "\nA ford.\n\n### Detail\n\nRopes.\n\n"
        );
        let second = section(&sections, "## Clues", 1);
        assert!(NOTE[second.body.clone()].starts_with("\nSecond."));
        assert!(NOTE[second.body.clone()].ends_with("%% ## Hidden %%\n\n"));
        assert_eq!(
            &NOTE[section(&sections, "# Session", 0).body.clone()],
            &NOTE[10..]
        );
        assert_eq!(&NOTE[section(&sections, "## End", 0).body.clone()], "");
    }

    fn at<'a>(folds: &NoteFolds, words: &'a str, key: HeadingKey) -> (&'a str, &'a str) {
        let fold = folds
            .folds()
            .iter()
            .find(|fold| fold.key == key)
            .expect("folded");
        (&words[fold.line.clone()], &words[fold.body.clone()])
    }

    /// A fold holds while its body has its bytes: a change above moves it, a change that
    /// touches its heading or body opens it (through the log: a check over the folds), and the
    /// same bytes back (an Undo) do not fold it again. Words that come whole are read once: the
    /// fold holds only where its heading has the body it hid.
    #[test]
    fn a_fold_holds_while_its_words_are_the_ones_it_hid() {
        let mut versions = Versions::new();
        let mut words = String::new();
        versions.loaded(&mut words, NOTE);
        let mut folds = NoteFolds::default();
        let all = |words: &str| 0..words.len();
        folds.follow(&versions.snapshot(&words));
        let sections = heading_sections(&words);
        let first = section(&sections, "## Clues", 0).clone();
        let now = versions.revision();
        assert!(folds.fold(now, &words, &first));
        assert!(!folds.fold(now, &words, &first), "already folded");
        assert!(
            !folds.fold(now, &words, section(&sections, "## End", 0)),
            "nothing under it"
        );
        let keys = |folds: &NoteFolds, window| -> Vec<HeadingKey> {
            folds.hidden(window).iter().map(|fold| fold.key).collect()
        };
        assert_eq!(keys(&folds, all(&words)), [first.key]);
        // A change above: the fold moves with its words, and a quiet follow changes nothing.
        versions.reset(&mut words, &NOTE.replace("Intro.", "Intro, longer."));
        assert!(
            !folds.fold(
                versions.revision(),
                &words,
                section(&sections, "# Session", 0)
            ),
            "a press from older words"
        );
        let revision = folds.revision();
        folds.follow(&versions.snapshot(&words));
        folds.follow(&versions.snapshot(&words));
        assert_eq!(folds.revision(), revision);
        assert_eq!(
            at(&folds, &words, first.key),
            ("## Clues", "\nA ford.\n\n### Detail\n\nRopes.\n\n")
        );
        // The caret at the heading's end does not open it; one byte inside the body does.
        let line = folds.folds()[0].line.end;
        assert!(!folds.open_at(all(&words), line..line, words.len()));
        let inside = folds.folds()[0].body.start + 2;
        assert!(folds.open_at(all(&words), inside..inside, words.len()));
        assert!(folds.revision() > revision);
        assert!(keys(&folds, all(&words)).is_empty());
        // A change inside the body opens it, and the old bytes back do not fold it again.
        assert!(folds.fold(versions.revision(), &words, &heading_sections(&words)[1]));
        versions.reset(&mut words, &NOTE.replace("A ford.", "A ford, cut."));
        folds.follow(&versions.snapshot(&words));
        assert!(!folds.is_folded(first.key));
        versions.reset(&mut words, NOTE);
        folds.follow(&versions.snapshot(&words));
        assert!(
            !folds.is_folded(first.key),
            "the Undo's bytes are not folded again"
        );
        // A change of the heading line opens it: its key is another one now.
        assert!(folds.fold(versions.revision(), &words, &first));
        versions.reset(&mut words, &NOTE.replacen("## Clues", "## Clues!", 1));
        folds.follow(&versions.snapshot(&words));
        assert!(!folds.is_folded(first.key));
        // Words from the file: the fold holds where its heading has the body it hid.
        versions.loaded(&mut words, NOTE);
        folds.follow(&versions.snapshot(&words));
        assert!(folds.fold(versions.revision(), &words, &first));
        versions.loaded(&mut words, &NOTE.replace("Intro.", "Intro, from the file."));
        folds.follow(&versions.snapshot(&words));
        assert_eq!(at(&folds, &words, first.key).0, "## Clues");
        versions.loaded(&mut words, &NOTE.replace("Ropes.", "Ropes, cut."));
        folds.follow(&versions.snapshot(&words));
        assert!(!folds.is_folded(first.key));
        // A folded section inside a folded one: only the outer body is hidden; a place in the
        // inner one opens both. A view whose window starts under a heading (a tile of one
        // section) hides nothing of that heading's fold.
        versions.loaded(&mut words, NOTE);
        folds.follow(&versions.snapshot(&words));
        let detail = section(&sections, "### Detail", 0).clone();
        assert!(folds.fold(versions.revision(), &words, &detail));
        assert!(folds.fold(versions.revision(), &words, &first));
        assert_eq!(keys(&folds, all(&words)), [first.key]);
        assert_eq!(keys(&folds, first.body.clone()), [detail.key]);
        assert!(keys(&folds, first.body.start..detail.line.end - 1).is_empty());
        let ropes = NOTE.find("Ropes").unwrap();
        assert!(folds.open_at(all(&words), ropes..ropes, words.len()));
        assert!(keys(&folds, all(&words)).is_empty());
    }
}
