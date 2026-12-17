//! Storylines are World entries. Only an explicit reminder calls for attention in a scene.
//! Ordinary links, including old Log lines, remain ordinary connections.
use super::{ContentIndex, Go, Item, WorldType, each_link, lines, sessions, world_type};
use crate::note_draft::headings::{block_id_start, headings};
use crate::note_editor::comments::Commented;
use imbl::{OrdMap, OrdSet};
use pulldown_cmark::{Event, Tag};
use std::{ops::Range, sync::Arc};

pub const STAGES: [&str; 5] = ["Pursuing", "Waiting", "Lead", "Set aside", "Resolved"];
pub use super::sections::STORYLINE as TEMPLATE;

pub const SECTION_HELP: &str = "Write the party’s next step under Party plan and any delays under Waiting for. Under Reminders, add a line like “- [[Court]]: Ask about the seal.” Add to Log records what happened.";

/// The prompt is part of the reader, never part of a saved note or a link target.
pub fn empty_sections(item: &Item) -> bool {
    is_story(item)
        && item
            .entry
            .body
            .strip_suffix('\n')
            .unwrap_or(&item.entry.body)
            .ends_with(TEMPLATE.trim())
}

pub fn is_story(item: &Item) -> bool {
    item.is_private()
        && item.entry.kind == "world"
        && world_type(&item.entry) == WorldType::STORYLINE
}

/// Keep an unfamiliar hand-written status exactly as it is.
pub fn group(item: &Item) -> (u8, String) {
    let status = super::status(&item.entry).trim();
    let stage = if status.is_empty() { "Lead" } else { status };
    STAGES
        .iter()
        .enumerate()
        .find(|(_, name)| name.eq_ignore_ascii_case(stage))
        .map_or_else(
            || (15, stage.to_owned()),
            |(i, name)| (10 + i as u8, (*name).into()),
        )
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Reminder {
    range: Range<usize>,
    original: String,
    target: String,
    link: String,
    pub words: String,
}

impl Reminder {
    /// A move in the source preserves the selection. A write still checks its range.
    pub fn same_prompt(&self, other: &Self) -> bool {
        self.original == other.original
    }

    pub fn describe(&self) -> String {
        format!("{} · {}", sessions::plain_links(&self.link), self.words)
    }

    pub(super) fn matches(&self, line: &lines::Line) -> bool {
        line.reminder.as_deref() == Some(self.original.as_str())
    }

    pub(super) fn unique(&self, file: &str) -> Option<Self> {
        let mut same = read(file).into_iter().filter(|cue| self.same_prompt(cue));
        let cue = same.next()?;
        same.next().is_none().then_some(cue)
    }

    /// Remove just the prompted bullet. A stale form never clears a different reminder.
    pub(super) fn record(&self, before: &str, outcome: &str) -> Result<String, String> {
        if self.unique(before).as_ref() != Some(self) {
            return Err(
                "The reminder changed. Check the note before recording the outcome.".into(),
            );
        }
        let mut after = before.to_owned();
        after.replace_range(self.range.clone(), "");
        lines::add_log(&after, &self.entry(outcome))
    }

    /// Recovery checks for the exact line the Log will contain after a save.
    pub(super) fn entry(&self, outcome: &str) -> String {
        let mut entry = format!("{outcome} · {}", self.link);
        if let Some(at) = block_id_start(&self.original) {
            entry.push(' ');
            entry.push_str(self.original[at..].trim_end());
        }
        entry
    }
}

/// A reminder is one plain list line directly under Reminders. Its first link names
/// the trigger. Do not mistake links in examples, comments or ordinary prose for triggers.
pub(crate) fn read(file: &str) -> Vec<Reminder> {
    let body = sessions::split_note(file).map_or(file, |(_, body)| body);
    let offset = file.len() - body.len();
    let found = headings(body);
    let comments = Commented::of(body);
    let mut reminders = Vec::new();
    let mut inside = false;
    for (event, range) in crate::note_editor::parse(body) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                inside = found
                    .starting_at(range.start)
                    .is_some_and(|i| found.as_slice()[i].words.eq_ignore_ascii_case("Reminders"));
            }
            Event::Start(Tag::Item) if inside && !comments.holds(range.start) => {
                // The parser starts even a quoted or nested item at its marker.
                // Clearing it would leave its prefix attached to the next line.
                if range.start != 0 && !body[..range.start].ends_with('\n') {
                    continue;
                }
                // The parser includes nested items and continuation paragraphs in
                // this span. Leave those to the editor. Keep any blank lines after it.
                let item = &body[range.clone()];
                let line = item.trim_end_matches(['\r', '\n']);
                let Some(text) = line.strip_prefix("- ") else {
                    continue;
                };
                if line.contains(['\r', '\n']) || line.contains("%%") {
                    continue;
                }
                let Some((span, false, target, _)) = each_link(text).into_iter().next() else {
                    continue;
                };
                if span.start != 0 {
                    continue;
                }
                let end = block_id_start(text).unwrap_or(text.len());
                let words = text[span.end..end]
                    .trim_start_matches([' ', ':', '—'])
                    .trim();
                if words.is_empty() {
                    continue;
                }
                let start = offset + range.start;
                let len = item.find('\n').map_or(item.len(), |n| n + 1);
                reminders.push(Reminder {
                    range: start..start + len,
                    original: line.to_owned(),
                    target,
                    link: text[span].to_owned(),
                    words: sessions::plain_links(words),
                });
            }
            _ => {}
        }
    }
    reminders
}

/// A source and the reminder's position on it, both in this index generation.
pub type Cue = (usize, usize);

/// The first reminders in reader order appear above the note. The rest are in a menu.
pub const INLINE: usize = 3;

pub fn cues(index: &ContentIndex, at: usize) -> impl Iterator<Item = Cue> + '_ {
    (0..index.items[at].reminders.len())
        .map(move |i| (at, i))
        .chain(
            index
                .stories
                .at(at)
                .filter(move |&(source, _)| source != at),
        )
}

/// One decision per reminder, shared by the journal, Reminders and live scenes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Destination {
    Note(usize),
    Warning(String),
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Stories {
    by_target: OrdMap<usize, OrdSet<Cue>>,
    by_story: OrdMap<usize, Arc<Vec<Destination>>>,
}

impl Stories {
    pub(crate) fn changed(&mut self, index: &ContentIndex, at: usize) {
        if let Some(old) = self.by_story.remove(&at) {
            for (i, destination) in old.iter().enumerate() {
                if let Destination::Note(target) = destination
                    && let Some(set) = self.by_target.get_mut(target)
                {
                    set.remove(&(at, i));
                    if set.is_empty() {
                        self.by_target.remove(target);
                    }
                }
            }
        }
        let item = &index.items[at];
        if item.reminders.is_empty() || index.duplicate_world.contains_key(&item.entry.path) {
            return;
        }
        let mut destinations = Vec::with_capacity(item.reminders.len());
        for (i, reminder) in item.reminders.iter().enumerate() {
            destinations.push(match index.follow(&reminder.target, item) {
                Go::Item(target, _) => {
                    self.by_target.entry(target).or_default().insert((at, i));
                    Destination::Note(target)
                }
                Go::Many(..) => Destination::Warning(format!(
                    "Several notes match {}. Add the folder to the link to see this reminder in play.",
                    reminder.link
                )),
                _ => Destination::Warning(format!(
                    "No note matches {}. Correct the link to see this reminder in play.",
                    reminder.link
                )),
            });
        }
        self.by_story.insert(at, Arc::new(destinations));
    }

    pub fn warning(&self, (story, i): Cue) -> Option<&str> {
        match self.by_story.get(&story)?.get(i)? {
            Destination::Note(_) => None,
            Destination::Warning(message) => Some(message),
        }
    }

    pub fn at(&self, target: usize) -> impl Iterator<Item = Cue> + '_ {
        self.by_target.get(&target).into_iter().flatten().copied()
    }

    pub fn places(&self) -> impl Iterator<Item = usize> + '_ {
        self.by_target.keys().copied()
    }

    pub fn targets(&self, story: usize) -> impl Iterator<Item = usize> + '_ {
        self.by_story
            .get(&story)
            .into_iter()
            .flat_map(|rows| rows.iter())
            .filter_map(|destination| match destination {
                Destination::Note(at) => Some(*at),
                Destination::Warning(_) => None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_preserves_other_lines_and_does_not_accept_a_moved_reminder() {
        let start = "---\nsplat_type: storyline\n---\n# The missing clerk\n## Reminders\n\n";
        let line = "- [[Places/Court|Court]]: Ask [[Halori]] who signed.\n";
        let end = "\n- [ ] A question [[Court]]\n\n~~~\n- [[Court]] example\n~~~\n\n%%\n- [[Court]] hidden\n%%\n## Log\n\n- [[Court]] yesterday.\n";
        let file = format!("{start}{line}{end}");
        let found = read(&file);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].target, "Places/Court");
        assert_eq!(found[0].words, "Ask Halori who signed.");
        let updated = found[0].record(&file, "No answer.").unwrap();
        assert!(updated.starts_with(&format!("{start}{end}")));
        assert!(updated.contains("No answer. · [[Places/Court|Court]]"));
        assert!(read(&updated).is_empty());
        assert!(
            found[0]
                .record(&format!("{file}\n%% unfinished\n"), "Late")
                .is_err(),
            "recording must not clear the reminder if the outcome would be hidden"
        );
        let nested = format!(
            "{start}- A list\n  - [[Court]]: Child.\n- Keep this.\n\n> - [[Court]]: Quoted.\n"
        );
        assert!(
            read(&nested).is_empty(),
            "only top-level reminder lines can be cleared"
        );
        let continued = format!("{start}{line}  Only if the clerk fled.\n{end}");
        assert!(
            found[0].record(&continued, "Late").is_err(),
            "never strand a new condition"
        );
        assert!(read(&continued).is_empty());
        assert!(
            found[0]
                .record(&file.replace("who signed", "again"), "Late")
                .is_err()
        );
    }
}
