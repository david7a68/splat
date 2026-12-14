//! Align equal source lines before counting, marking or navigating changes.

/// Two texts' lines aligned for a side-by-side comparison: each
/// row's line on each side (`None`: no line there), how many rows differ, and the first row of
/// each run of differing rows (a `Next difference` stop). For a view that keeps it between
/// frames itself (the GPUI comparison keeps it until either text changes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aligned {
    pub rows: Vec<AlignedLine>,
    pub changed: usize,
    pub groups: Vec<usize>,
}

/// Keep the comparison decision on the row whose original words are shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlignedLine {
    pub sides: [Option<String>; 2],
    pub differs: bool,
}

impl Aligned {
    /// Compare by a domain key but always show every original line on each side.
    pub fn by_line(text: [&str; 2], key: impl Fn(&str) -> String) -> Self {
        let lines = text.map(|text| text.lines().collect::<Vec<_>>());
        let keys = lines
            .each_ref()
            .map(|side| side.iter().map(|line| key(line)).collect::<Vec<_>>());
        align(&lines, &keys)
    }
}

/// Align `text`'s two sides (`[draft, disk]`): about n × m line comparisons, so a caller keeps
/// the result while the texts stay.
pub fn aligned(text: [&str; 2]) -> Aligned {
    let lines = text.map(|text| text.lines().collect::<Vec<_>>());
    align(&lines, &lines)
}

fn align<T: Eq>(lines: &[Vec<&str>; 2], keys: &[Vec<T>; 2]) -> Aligned {
    let mut anchors = Vec::new();
    matching_lines(&keys[0], &keys[1], [0, 0], &mut anchors);
    let mut aligned = Aligned::default();
    let mut start = [0, 0];
    for (left, right) in anchors
        .into_iter()
        .chain([(lines[0].len(), lines[1].len())])
    {
        let end = [left, right];
        let count = (left - start[0]).max(right - start[1]);
        if count > 0 {
            aligned.groups.push(aligned.rows.len());
            aligned.changed += count;
        }
        for offset in 0..count {
            aligned.rows.push(AlignedLine {
                sides: [0, 1].map(|side| {
                    lines[side][start[side]..end[side]]
                        .get(offset)
                        .map(|line| (*line).to_owned())
                }),
                differs: true,
            });
        }
        if left < lines[0].len() {
            aligned.rows.push(AlignedLine {
                sides: [
                    Some(lines[0][left].to_owned()),
                    Some(lines[1][right].to_owned()),
                ],
                differs: false,
            });
        }
        start = [left + 1, right + 1];
    }
    aligned
}

/// Hirschberg's longest common subsequence uses linear working memory. Trim shared
/// ends first so a small edit in a long note does not compare the whole note.
fn matching_lines<T: Eq>(
    left: &[T],
    right: &[T],
    mut base: [usize; 2],
    out: &mut Vec<(usize, usize)>,
) {
    let prefix = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    out.extend((0..prefix).map(|i| (base[0] + i, base[1] + i)));
    let (left, right) = (&left[prefix..], &right[prefix..]);
    base = [base[0] + prefix, base[1] + prefix];
    let suffix = left
        .iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&left[..left.len() - suffix], &right[..right.len() - suffix]);
    if a.len() == 1 {
        if let Some(at) = b.iter().position(|line| line == &a[0]) {
            out.push((base[0], base[1] + at));
        }
    } else if !a.is_empty() && !b.is_empty() {
        let middle = a.len() / 2;
        let forward = lengths(a[..middle].iter(), b.iter());
        let backward = lengths(a[middle..].iter().rev(), b.iter().rev());
        let split = (0..=b.len())
            .max_by_key(|&i| forward[i] + backward[b.len() - i])
            .unwrap();
        drop((forward, backward));
        matching_lines(&a[..middle], &b[..split], base, out);
        matching_lines(
            &a[middle..],
            &b[split..],
            [base[0] + middle, base[1] + split],
            out,
        );
    }
    out.extend((0..suffix).map(|i| (base[0] + a.len() + i, base[1] + b.len() + i)));
}

fn lengths<'a, T: Eq + 'a>(
    left: impl Iterator<Item = &'a T>,
    right: impl Iterator<Item = &'a T> + Clone,
) -> Vec<usize> {
    let mut lengths = vec![0; right.clone().count() + 1];
    for a in left {
        let mut previous = 0;
        for (j, b) in right.clone().enumerate() {
            let old = lengths[j + 1];
            lengths[j + 1] = if a == b {
                previous + 1
            } else {
                lengths[j].max(old)
            };
            previous = old;
        }
    }
    lengths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alignment_preserves_both_sources_and_marks_only_real_gaps() {
        for (left, right, expected) in [
            (
                "one\nremoved\ntwo",
                "one\ntwo",
                vec![
                    [Some("one"), Some("one")],
                    [Some("removed"), None],
                    [Some("two"), Some("two")],
                ],
            ),
            (
                "one\ntwo",
                "one\nadded\ntwo",
                vec![
                    [Some("one"), Some("one")],
                    [None, Some("added")],
                    [Some("two"), Some("two")],
                ],
            ),
            (
                "old\nsame\nold",
                "new\nsame\nnew",
                vec![
                    [Some("old"), Some("new")],
                    [Some("same"), Some("same")],
                    [Some("old"), Some("new")],
                ],
            ),
        ] {
            let result = aligned([left, right]);
            let rows: Vec<_> = result
                .rows
                .iter()
                .map(|row| row.sides.each_ref().map(Option::as_deref))
                .collect();
            assert_eq!(rows, expected);
        }
    }

    #[test]
    fn repeated_and_empty_lines_keep_the_longest_unchanged_sequence() {
        // Exhaust all short notes over two words and blank lines. This also covers
        // empty files, insertions at either end, unequal replacements and repeats.
        let mut notes = vec![String::new()];
        for len in 1..=4 {
            for mut code in 0..3_usize.pow(len) {
                let mut note = String::new();
                for _ in 0..len {
                    note.push_str(["a\n", "b\n", "\n"][code % 3]);
                    code /= 3;
                }
                notes.push(note);
            }
        }
        for left in &notes {
            for right in &notes {
                let result = aligned([left, right]);
                for (side, source) in [left, right].iter().enumerate() {
                    assert!(
                        result
                            .rows
                            .iter()
                            .filter_map(|row| row.sides[side].as_deref())
                            .eq(source.lines())
                    );
                }
                let equal = result
                    .rows
                    .iter()
                    .filter(|row| row.sides[0] == row.sides[1])
                    .count();
                // Independent full-table LCS oracle for these small inputs.
                let a: Vec<_> = left.lines().collect();
                let b: Vec<_> = right.lines().collect();
                let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
                for (i, a) in a.iter().enumerate() {
                    for (j, b) in b.iter().enumerate() {
                        table[i + 1][j + 1] = if a == b {
                            table[i][j] + 1
                        } else {
                            table[i][j + 1].max(table[i + 1][j])
                        };
                    }
                }
                assert_eq!(equal, table[a.len()][b.len()], "{left:?} vs {right:?}");
                assert!(
                    result
                        .rows
                        .iter()
                        .all(|row| row.sides.iter().any(Option::is_some))
                );
                assert_eq!(result.changed + equal, result.rows.len());
                let mut previous_equal = true;
                let mut groups = Vec::new();
                for (at, row) in result.rows.iter().enumerate() {
                    let [a, b] = &row.sides;
                    assert_eq!(row.differs, a != b, "the mark belongs to its line");
                    if previous_equal && a != b {
                        groups.push(at);
                    }
                    previous_equal = a == b;
                }
                assert_eq!(result.groups, groups);
            }
        }
    }
}
