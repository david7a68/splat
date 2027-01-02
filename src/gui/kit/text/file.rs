//! Shorten only the words that are not needed to distinguish namesakes.
//! The caller supplies the width check, so the same rules work in a list and a table.
use crate::library::FileClue;

#[derive(Clone, Copy)]
enum Span {
    Word,
    Letters,
    Mark,
}

#[derive(Clone, Copy)]
enum Keep {
    Folders,
    Parts { earlier: Span, last: Span },
    LastWord,
}

/// Every split matters. The same year or compass point can occur in two
/// different series. Merge overlapping spans without spending room on gaps.
fn marked_name(
    shown: &mut String,
    name: &str,
    hits: &[usize],
    start: usize,
    earlier: Span,
    last_span: Span,
) {
    let mut through = 0;
    for &at in hits {
        let first = at - start;
        let last = name.ceil_char_boundary(first + 1);
        let span = if Some(&at) == hits.last() {
            last_span
        } else {
            earlier
        };
        let (left, right) = match span {
            Span::Word => {
                if first < through {
                    continue;
                }
                let sep = [' ', '-', '_'];
                let left = name[..first].rfind(sep).map_or(0, |at| at + 1);
                let right = name[last..].find(sep).map_or(name.len(), |at| last + at);
                (left, right)
            }
            Span::Mark => (first, last),
            Span::Letters => (
                name.floor_char_boundary(first.saturating_sub(1)),
                name.ceil_char_boundary(last + 2),
            ),
        };
        if right <= through {
            continue;
        }
        if left > through {
            shown.push('…');
        }
        shown.push_str(&name[left.max(through)..right]);
        through = right;
    }
    if through < name.len() {
        shown.push('…');
    }
}

/// Keep each branch of the path that separated namesakes, in its original
/// order. A difference can fall on a slash or at the end of a shorter word.
fn file_parts(file: &FileClue, keep: Keep, whole_file: bool) -> String {
    let mut marks = file.differences();
    let mut start = 0;
    let mut shown = String::new();
    let mut omitted = false;
    for part in file.split_inclusive('/') {
        let name = part.trim_end_matches('/');
        let end = start + name.len();
        let (hits, rest) = marks.split_at(marks.partition_point(|&at| at <= end));
        marks = rest;
        let filename = part == name;
        if hits.is_empty() && !filename {
            omitted = true;
            start += part.len();
            continue;
        }
        if omitted && matches!(keep, Keep::Folders) {
            shown.push_str("…/");
        }
        omitted = false;
        let spans = match keep {
            Keep::Folders => None,
            Keep::Parts { earlier, last } => Some((earlier, last)),
            Keep::LastWord => {
                let last = if marks.is_empty() {
                    Span::Word
                } else {
                    Span::Mark
                };
                Some((Span::Mark, last))
            }
        };
        if let Some((earlier, last)) = spans
            && !(whole_file && filename)
        {
            // A common filename can be longer than the entire label. Only the
            // folder marks are essential in that case. Keep the start if possible.
            if hits.is_empty() {
                if matches!(last, Span::Word) {
                    shown.extend(name.chars().take(4));
                }
                shown.push('…');
            } else {
                marked_name(&mut shown, name, hits, start, earlier, last);
            }
        } else {
            shown.push_str(name);
        }
        if !filename {
            shown.push('/');
        }
        start += part.len();
    }
    shown
}

pub(super) fn shorten(file: &FileClue, fits: impl Fn(&str) -> bool) -> Option<String> {
    if fits(file) {
        return Some(file.full().to_owned());
    }
    if file.differences().is_empty() {
        return None;
    }
    // Keep the last marked word of each folder (often a year) before
    // giving up words in earlier folders to fit the last one.
    // Even the smallest candidate includes every marked character.
    use Span::{Letters, Mark, Word};
    let parts = |earlier, last| Keep::Parts { earlier, last };
    for (keep, whole_file) in [
        (Keep::Folders, true),
        (parts(Word, Word), true),
        (parts(Word, Word), false),
        (parts(Letters, Word), true),
        (parts(Letters, Word), false),
        (parts(Mark, Word), false),
        (Keep::LastWord, false),
        (parts(Letters, Letters), true),
        (parts(Letters, Letters), false),
        (parts(Mark, Mark), false),
    ] {
        let short = file_parts(file, keep, whole_file);
        if fits(&short) {
            return Some(short);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // Test every cut between the smallest useful label and the complete line.
    // The GUI checks real text widths. Here each character takes one space.
    fn check(paths: &[&str], minimum: usize, required: &[&str]) {
        let files = FileClue::for_paths(paths);
        assert_eq!(files.len(), required.len());
        for width in minimum..=paths.iter().map(|p| p.chars().count()).max().unwrap() {
            let mut seen = HashSet::new();
            for (file, word) in files.iter().zip(required) {
                let line = shorten(file, |s| s.chars().count() <= width)
                    .unwrap_or_else(|| panic!("{file} does not fit {width}"));
                assert!(line.chars().count() <= width, "{line} exceeds {width}");
                assert!(line.contains(word), "{file} lost {word} at {width}: {line}");
                assert!(
                    seen.insert(line.clone()),
                    "{file} repeats {line} at {width}"
                );
            }
        }
    }

    #[test]
    fn the_parent_and_its_child_stay_distinct_at_each_cut() {
        // Only the folders distinguish the two long files. The other two share their folders.
        check(
            &[
                "Items/Treasures gathered from the shores of the distant Westport/Watch/A relic found beside the well on the long road from the old watchtower.md",
                "Items/Treasures gathered from the shores of the distant Eastport/Watch/A relic found beside the well on the long road from the old watchtower.md",
                "Items/Treasures gathered from the shores of the distant Westport/Watch/A.md",
                "Items/Treasures gathered from the shores of the distant Eastport/Watch/B.md",
            ],
            20,
            &["Westport", "Eastport", "A.md", "B.md"],
        );
        check(
            &[
                "Items/Treasures gathered from the shores of Westport/Glimmer.md",
                "Items/Treasures gathered from the shores of Westport/Watch/Glimmer.md",
                "Items/Mountain/Watch/Glimmer.md",
            ],
            11,
            &["T", "Watch", "M"],
        );
        check(
            &["West/G.md", "West/West/G.md"],
            10,
            &["West/", "West/West/"],
        );
        check(
            &[
                "Items/Coastal caves/G.md",
                "Items/Coastal caves/Old/G.md",
                "Items/Mountain/Old/G.md",
            ],
            9,
            &["C", "Old", "M"],
        );
    }

    #[test]
    fn both_series_and_both_years_survive_the_cut() {
        // A subfolder follows the year. Both parts must fit together.
        check(
            &[
                "Items/bestiary-of-the-marches-2014/East/A.md",
                "Items/bestiary-of-the-marches-2014/West/A.md",
                "Items/bestiary-of-the-marches-2024/East/A.md",
                "Items/bestiary-of-the-marches-2024/West/A.md",
                "Items/monsters/East/A.md",
                "Items/monsters/West/A.md",
            ],
            14,
            &[
                "2014/East/",
                "2014/West/",
                "2024/East/",
                "2024/West/",
                "monsters/East/",
                "monsters/West/",
            ],
        );
        check(
            &[
                "Items/bestiary-of-the-marches-2014/A.md",
                "Items/bestiary-of-the-marches-2024/A.md",
                "Items/codex-of-the-marshes-2014/A.md",
                "Items/codex-of-the-marshes-2024/A.md",
                "Items/monsters/A.md",
            ],
            9,
            &["2014", "2024", "2014", "2024", "m"],
        );
    }
}
