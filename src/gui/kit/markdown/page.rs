//! A note as a page: the types of its headings, the space around them and the looks of its quotes.
//! The Reader and the note editor take them from here, so a block that opens moves nothing.
use super::parse::Block;
use super::source::BlockSource;
use crate::gui::icons;
use crate::gui::theme::{L, S, Type, TypeFace, XL, XS, XXL, colors};
use gpui::{Hsla, Pixels, px};
use pulldown_cmark::HeadingLevel;

/// A heading stands close to its own words.
pub(super) const BELOW: Pixels = S;
/// Between a heading and the heading of its first part.
const BETWEEN: Pixels = L;

/// The headings of a DM's note. The first step is the type of the note's own title.
pub(crate) const fn heading_type(level: HeadingLevel) -> Type {
    match level {
        HeadingLevel::H1 => Type::Display,
        HeadingLevel::H2 => Type::Title,
        HeadingLevel::H3 => Type::Section,
        _ => Type::ProseStrong,
    }
}

/// The parts of an entry, such as Traits and Actions, are one step, with a rule.
pub(super) const fn entry_heading_type(level: HeadingLevel) -> Type {
    match level {
        HeadingLevel::H1 => Type::Title,
        HeadingLevel::H2 | HeadingLevel::H3 => Type::Section,
        _ => Type::ProseStrong,
    }
}

/// A plain quote, or a callout by the family of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Quote {
    Plain,
    Callout,
    ReadAloud,
    Secret,
    Warning,
}

impl Quote {
    pub fn of(kind: &str) -> Self {
        let mut kind = kind.to_lowercase();
        kind.retain(|c| !matches!(c, '-' | '_'));
        match kind.as_str() {
            "readaloud" | "read" | "narration" | "boxedtext" => Self::ReadAloud,
            "secret" | "secrets" | "hidden" | "dm" | "gm" | "dmonly" | "gmonly" => Self::Secret,
            "warning" | "caution" | "attention" | "danger" | "error" | "bug" | "failure"
            | "fail" | "missing" | "trap" | "hazard" => Self::Warning,
            _ => Self::Callout,
        }
    }

    pub fn icon(self) -> Option<&'static str> {
        match self {
            Self::Plain | Self::Callout => None,
            Self::ReadAloud => Some(icons::READ_ALOUD),
            Self::Secret => Some(icons::ABSENT),
            Self::Warning => Some(icons::WARN),
        }
    }

    /// The colour of its bar and its icon, and its ground.
    pub fn colors(self) -> (Hsla, Option<Hsla>) {
        let c = colors();
        match self {
            Self::Plain | Self::Callout => (c.rule, None),
            Self::ReadAloud => (c.text, Some(c.raised)),
            Self::Secret => (c.faint, Some(c.well)),
            Self::Warning => (c.result.warning, Some(c.result.warning.alpha(0.1))),
        }
    }
}

pub(super) fn above(level: HeadingLevel) -> Pixels {
    match level {
        HeadingLevel::H1 | HeadingLevel::H2 => XXL,
        _ => XL + XS,
    }
}

/// Spaces the lines of a note in the editor, where each empty line of the file has a row. One empty
/// line beside a heading is the space there. Without it, the heading makes the space. `writing`:
/// the empty line that the next words go on, which stands as they will.
pub(super) fn space(blocks: &mut [Block], sources: &[Option<BlockSource>], writing: Option<usize>) {
    let marks = |block: &Block| matches!(block, Block::Heading(_) | Block::Anchor(_));
    let shown: Vec<usize> = (0..blocks.len())
        .filter(|&at| !marks(&blocks[at]))
        .collect();
    let level = |blocks: &[Block], at: Option<usize>| match &blocks[at?] {
        Block::Paragraph(p) => p.heading,
        _ => None,
    };
    let blank = |blocks: &[Block], n: usize| {
        let source = sources[shown[n]].as_ref();
        let waits = source.is_some_and(|line| writing == Some(line.range.start));
        matches!(blocks[shown[n]], Block::Blank(_)) && !waits
    };
    // One empty line with something below it.
    let single = |blocks: &[Block], n: usize| {
        let source = sources[shown[n]].as_ref();
        let one = source.is_some_and(|line| line.lines.len() == 1);
        blank(blocks, n) && one && n + 1 < shown.len()
    };
    for n in 0..shown.len() {
        let (over, under) = (n.checked_sub(1), Some(n + 1).filter(|n| *n < shown.len()));
        let near = |n: Option<usize>| level(blocks, n.map(|n| shown[n]));
        let (heading, next) = (near(over), near(under));
        if single(blocks, n) {
            let height = match (heading, next) {
                (Some(_), Some(_)) => BETWEEN,
                (None, Some(level)) if over.is_some() => above(level),
                (Some(_), None) => BELOW,
                _ => continue,
            };
            blocks[shown[n]] = Block::Blank(height);
        } else if let Some(level) = near(Some(n)) {
            let before = match over.filter(|n| !blank(blocks, *n)) {
                Some(_) if heading.is_some() => BETWEEN - BELOW,
                Some(_) => above(level),
                None => px(0.0),
            };
            let after = under
                .filter(|n| !single(blocks, *n))
                .map_or(px(0.0), |_| BELOW);
            if let Block::Paragraph(p) = &mut blocks[shown[n]] {
                (p.before, p.after) = (before, after);
            }
        }
    }
}
