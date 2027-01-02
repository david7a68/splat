//! Two texts, line beside line.
use similar::{Algorithm, DiffTag, capture_diff_slices};

/// `changed` counts the rows that differ. `groups` holds the first row of each run of them, a
/// stop of `Next difference`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Aligned {
    pub rows: Vec<AlignedLine>,
    pub changed: usize,
    pub groups: Vec<usize>,
    /// Draft headings by aligned row, including gaps for disk-only lines.
    headings: Vec<(usize, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AlignedLine {
    pub sides: [Option<String>; 2],
    pub differs: bool,
}

/// Two Markdown bodies. A leading horizontal rule belongs to the body.
pub fn aligned(text: [&str; 2]) -> Aligned {
    Aligned::lines(text, str::to_owned).with_headings(text[0], 0)
}

/// Text that is not a Markdown note, such as recording settings.
pub fn plain(text: [&str; 2]) -> Aligned {
    Aligned::lines(text, str::to_owned)
}

impl Aligned {
    /// Compare complete notes, including their properties. Only the body has headings.
    /// Lines with the same key match and each side still shows its own words.
    pub fn note_by_line(text: [&str; 2], key: impl Fn(&str) -> String) -> Self {
        let start = splat_content::split_note(text[0]).map_or(0, |(front, _)| front.len());
        Self::lines(text, key).with_headings(text[0], start)
    }

    fn with_headings(mut self, draft: &str, start: usize) -> Self {
        let headings = super::headings::headings(&draft[start..]);
        let mut headings = headings.iter().peekable();
        let draft_rows = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.sides[0].is_some());
        let mut offset = 0;
        for ((row, _), line) in draft_rows.zip(draft.split_inclusive('\n')) {
            if let Some(heading) = headings.next_if(|h| start + h.lines.start == offset) {
                self.headings.push((row, heading.words.clone()));
            }
            offset += line.len();
        }
        self
    }

    fn lines(text: [&str; 2], key: impl Fn(&str) -> String) -> Self {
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
            changed => crate::design::count(changed, "line differs", "lines differ"),
        };
        let end = self.headings.partition_point(|(at, _)| *at <= row);
        match self.headings[..end].last() {
            Some((_, heading)) => format!("{count} · Under the heading “{heading}”"),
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
    let by_word = Aligned::note_by_line(["# Ash\nHP: 5", "# Ash\nhp: 5"], str::to_lowercase);
    assert_eq!(
        by_word.summary_at(1),
        "No lines differ · Under the heading “Ash”"
    );
    let section = aligned([
        "  ## What happened ##\n#npc\nMine\n```\n# Example\n```\nLater",
        "  ## What happened ##\n#npc\nTheirs\n```\n# Example\n```\nNow",
    ]);
    assert_eq!(section.groups, [2, 6]);
    for row in &section.groups {
        assert_eq!(
            section.summary_at(*row),
            "2 lines differ · Under the heading “What happened”"
        );
    }
    let settings = plain(["# Comment\nMine", "# Comment\nTheirs"]);
    assert_eq!(settings.summary_at(1), "1 line differs");

    let note = Aligned::note_by_line(
        [
            "---\nsplat_name: Ford\n---\n\n## Party\nMine",
            "---\nsplat_name: Shrine\n---\nOutside\n\n## Party\nTheirs",
        ],
        str::to_owned,
    );
    assert_eq!(note.groups, [1, 3, 6]);
    assert_eq!(note.summary_at(1), "3 lines differ");
    assert_eq!(note.summary_at(4), "3 lines differ");
    assert_eq!(
        note.summary_at(5),
        "3 lines differ · Under the heading “Party”"
    );
    assert_eq!(note.summary_at(6), note.summary_at(5));

    // In a body, the same dashes can be a rule and a heading underline.
    let body = aligned(["---\nFord\n---\nMine", "---\nFord\n---\nTheirs"]);
    assert_eq!(
        body.summary_at(3),
        "1 line differs · Under the heading “Ford”"
    );
}
