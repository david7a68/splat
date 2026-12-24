//! Cell boundaries for both Markdown comments and table edits.
use std::ops::Range;

pub const BLANKS: [char; 2] = [' ', '\t'];

#[derive(Clone, Debug)]
pub struct Slot {
    pub padded: Range<usize>,
    pub words: Range<usize>,
}

fn separators(line: &str) -> impl Iterator<Item = usize> {
    line.match_indices('|')
        .map(|(at, _)| at)
        .filter(move |&at| !line[..at].ends_with('\\'))
}

/// As the parser cuts them: the first bar is optional, and nothing after the last is a cell.
pub fn slots(row: &str, start: usize) -> Vec<Slot> {
    let line = row.trim_end_matches(['\n', '\r']);
    let lead = line.len() - line.trim_start_matches(BLANKS).len();
    let mut from = lead + usize::from(line[lead..].starts_with('|'));
    let mut ends: Vec<usize> = separators(line).filter(|&bar| bar >= from).collect();
    let last = ends.last().map_or(from, |bar| bar + 1);
    if !line[last..].trim_matches(BLANKS).is_empty() {
        ends.push(line.len());
    }
    let slot = |to: usize| {
        let raw = &line[from..to];
        let words = raw.trim_matches(BLANKS);
        let lead = if words.is_empty() {
            raw.len() / 2
        } else {
            raw.len() - raw.trim_start_matches(BLANKS).len()
        };
        let at = start + from + lead;
        let padded = start + from..start + to;
        from = to + 1;
        Slot {
            padded,
            words: at..at + words.len(),
        }
    };
    ends.into_iter().map(slot).collect()
}

pub fn excess(row: &str, start: usize, head: usize) -> Vec<Range<usize>> {
    let extra = slots(row, start).into_iter().skip(head);
    extra.map(|slot| slot.words).collect()
}
