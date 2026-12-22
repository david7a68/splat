//! Two texts, line beside line.
use similar::{Algorithm, DiffTag, capture_diff_slices};

/// `changed` counts the rows that differ. `groups` holds the first row of each run of them, a
/// stop of `Next difference`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Aligned {
    pub rows: Vec<AlignedLine>,
    pub changed: usize,
    pub groups: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AlignedLine {
    pub sides: [Option<String>; 2],
    pub differs: bool,
}

pub fn aligned(text: [&str; 2]) -> Aligned {
    Aligned::by_line(text, str::to_owned)
}

impl Aligned {
    /// Lines with one key are the same line; each side still shows its own words.
    pub fn by_line(text: [&str; 2], key: impl Fn(&str) -> String) -> Self {
        let lines = text.map(|text| text.lines().collect::<Vec<_>>());
        let keys = lines
            .each_ref()
            .map(|side| side.iter().map(|line| key(line)));
        let [draft, disk] = keys.map(Iterator::collect::<Vec<_>>);
        let mut aligned = Self::default();
        for op in capture_diff_slices(Algorithm::Myers, &draft, &disk) {
            let ranges = [op.old_range(), op.new_range()];
            let differs = op.tag() != DiffTag::Equal;
            let count = ranges[0].len().max(ranges[1].len());
            if differs {
                aligned.groups.push(aligned.rows.len());
                aligned.changed += count;
            }
            aligned.rows.extend((0..count).map(|offset| AlignedLine {
                sides: [0, 1].map(|side| {
                    let line = lines[side][ranges[side].clone()].get(offset);
                    line.map(|line| (*line).to_owned())
                }),
                differs,
            }));
        }
        aligned
    }

    /// How many lines differ, and the heading that `row` stands under.
    pub fn summary_at(&self, row: usize) -> String {
        let count = match self.changed {
            0 => "No lines differ".to_owned(),
            changed => super::count(changed, "line differs", "lines differ"),
        };
        let above = self.rows.iter().take(row + 1).rev();
        let mut above = above.filter_map(|row| row.sides[0].as_deref());
        match above.find(|words| words.trim_start().starts_with('#')) {
            Some(heading) => format!(
                "{count} · Under the heading “{}”",
                heading.trim_start_matches('#').trim()
            ),
            None => count,
        }
    }
}

#[test]
fn a_comparison_shows_every_line_and_marks_only_the_different_ones() {
    for (left, right, changed, groups) in [
        ("one\nremoved\ntwo", "one\ntwo", 1, vec![1]),
        ("one\ntwo", "added\none\ntwo", 1, vec![0]),
        ("one\nold\ntwo", "one\nnew\nextra\ntwo", 2, vec![1]),
        (
            "same\nold\nsame\nlast",
            "same\nsame\nnew\nlast",
            2,
            vec![1, 3],
        ),
        ("one\ntwo\nthree", "x\ntwo\ny", 2, vec![0, 2]),
        ("", "added", 1, vec![0]),
        ("one\n\ntwo", "one\n\ntwo", 0, vec![]),
    ] {
        let aligned = aligned([left, right]);
        assert_eq!(
            (aligned.changed, &aligned.groups),
            (changed, &groups),
            "{left:?} {right:?}"
        );
        for (side, text) in [left, right].into_iter().enumerate() {
            let shown = aligned
                .rows
                .iter()
                .filter_map(|row| row.sides[side].as_deref());
            assert!(shown.eq(text.lines()), "{left:?} {right:?}");
        }
        for row in &aligned.rows {
            assert_eq!(row.differs, row.sides[0] != row.sides[1]);
        }
    }
    let by_word = Aligned::by_line(["# Ash\nHP: 5", "# Ash\nhp: 5"], str::to_lowercase);
    assert_eq!(
        by_word.summary_at(1),
        "No lines differ · Under the heading “Ash”"
    );
}
