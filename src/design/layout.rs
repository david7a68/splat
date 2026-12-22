//! Layout decisions that several pages share.
use super::{L, S, XS};
use std::ops::Range;

/// The folder alone tells two notes apart when the picker already shows the file name.
pub fn picker_folder<'a>(path: &'a str, name: &str) -> Option<&'a str> {
    let (folder, file) = path.rsplit_once('/')?;
    let stem = file.strip_suffix(".md").unwrap_or(file);
    stem.eq_ignore_ascii_case(name.trim()).then_some(folder)
}

/// The space between two actions on a title line.
pub const ACTION_GAP: f32 = XS;

/// The space from a title to its first action. A quiet action has `S` of its own before its words.
pub fn title_lead_in(first_is_quiet: bool) -> f32 {
    if first_is_quiet { L - S } else { L }
}

/// No action of a title line vanishes or loses its word.
#[derive(Debug, PartialEq, Eq)]
pub enum TitlePlacement {
    OnTitle,
    /// The rows of actions under the title.
    Under(Vec<Range<usize>>),
}

/// Where the actions of these `widths` go: beside the title when all of them fit in `beside`, else
/// under it, in as few rows of the width `under` as they need.
pub fn title_placement(
    title: f32,
    lead_in: f32,
    widths: &[f32],
    beside: f32,
    under: f32,
) -> TitlePlacement {
    let row = |widths: &[f32]| {
        widths.iter().sum::<f32>() + ACTION_GAP * widths.len().saturating_sub(1) as f32
    };
    if widths.is_empty() || title + lead_in + row(widths) <= beside {
        return TitlePlacement::OnTitle;
    }
    let mut rows = Vec::new();
    let mut start = 0;
    for end in 1..widths.len() {
        if row(&widths[start..=end]) > under {
            rows.push(start..end);
            start = end;
        }
    }
    rows.push(start..widths.len());
    TitlePlacement::Under(rows)
}

/// An unsaved draft that keeps an Encounters editor open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    Group,
    Encounter,
    Creature,
}

impl Unsaved {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Group => "Save or discard this group first.",
            Self::Encounter => "Save or discard the open encounter first.",
            Self::Creature => "Save or discard the changes to this creature first.",
        }
    }
}

#[test]
#[expect(clippy::single_range_in_vec_init, reason = "one row of actions")]
fn title_actions_move_under_the_title_and_wrap_whole() {
    use TitlePlacement::{OnTitle, Under};
    let place = |title, beside, under| title_placement(title, 8., &[50., 50., 50.], beside, under);
    assert_eq!(place(100., 266., 0.), OnTitle);
    assert_eq!(place(100., 265., 158.), Under(vec![0..3]));
    assert_eq!(place(100., 265., 157.), Under(vec![0..2, 2..3]));
    assert_eq!(place(100., 265., 10.), Under(vec![0..1, 1..2, 2..3]));
}
