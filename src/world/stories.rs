//! Storylines are World entries. Only an explicit reminder calls for attention in a scene.
//! Ordinary links, including old Log lines, remain ordinary connections.
use super::{ContentIndex, Go, Item, WorldType, each_link, lines, sessions, world_type};
use crate::note_draft::headings::{Kind, headings};
use crate::note_editor::comments::Commented;
use imbl::{OrdMap, OrdSet};
use std::{ops::Range, sync::Arc};

pub const STAGES: [&str; 5] = ["Pursuing", "Waiting", "Lead", "Set aside", "Resolved"];
pub const TEMPLATE: &str = "\n## Party plan\n\n## Waiting for\n\n## Reminders\n\n## Log\n";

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    range: Range<usize>,
    original: String,
    target: String,
    link: String,
    pub words: String,
}

impl Reminder {
    pub fn describe(&self) -> String {
        format!("{} · {}", sessions::plain_links(&self.link), self.words)
    }

    /// Remove just the prompted bullet. A stale form never clears a different reminder.
    pub(super) fn record(&self, before: &str, outcome: &str) -> Result<String, String> {
        let Some(current) = read(before).into_iter().find(|r| r == self) else {
            return Err(
                "The reminder changed. Check the note before recording the outcome.".into(),
            );
        };
        let mut after = before.to_owned();
        after.replace_range(current.range, "");
        Ok(lines::add_log(
            &after,
            &format!("{outcome} · {}", self.link),
        ))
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
    for block in found.blocks(body, 0..body.len()) {
        match block.kind {
            Kind::Heading => {
                inside = found
                    .starting_at(block.lines.start)
                    .is_some_and(|i| found.as_slice()[i].words.eq_ignore_ascii_case("Reminders"));
            }
            Kind::Words(line) if inside && !comments.holds(block.lines.start) => {
                let Some(text) = line.strip_prefix("- ") else {
                    continue;
                };
                let Some((span, false, target, _)) = each_link(text).into_iter().next() else {
                    continue;
                };
                if span.start != 0 || line.contains("%%") {
                    continue;
                }
                let words = text[span.end..].trim_start_matches([' ', ':', '—']).trim();
                if words.is_empty() {
                    continue;
                }
                reminders.push(Reminder {
                    range: offset + block.lines.start..offset + block.lines.end,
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
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Stories {
    by_target: OrdMap<usize, OrdSet<Cue>>,
    by_story: OrdMap<usize, Arc<Vec<(usize, usize)>>>,
}

impl Stories {
    pub(crate) fn changed(&mut self, index: &ContentIndex, at: usize) {
        if let Some(old) = self.by_story.remove(&at) {
            for &(target, i) in old.iter() {
                if let Some(set) = self.by_target.get_mut(&target) {
                    set.remove(&(at, i));
                    if set.is_empty() {
                        self.by_target.remove(&target);
                    }
                }
            }
        }
        let item = &index.items[at];
        if item.reminders.is_empty() || index.duplicate_world.contains_key(&item.entry.path) {
            return;
        }
        let mut linked = Vec::new();
        for (i, reminder) in item.reminders.iter().enumerate() {
            if let Go::Item(target, _) = index.resolve_link(&reminder.target, None) {
                self.by_target.entry(target).or_default().insert((at, i));
                linked.push((target, i));
            }
        }
        if !linked.is_empty() {
            self.by_story.insert(at, Arc::new(linked));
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
            .flat_map(|rows| rows.iter().map(|&(at, _)| at))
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
                .record(&file.replace("who signed", "again"), "Late")
                .is_err()
        );
    }
}
