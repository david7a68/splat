//! Notes for the property tests: whole blocks with gaps, or short pieces full of marks.
use proptest::prelude::*;

const BLOCKS: &[&str] = &[
    "# Wolves at the ford",
    "The party rode east.\nAnd **on**.",
    "A **strong** word, an *italic* one, a [link](https://example.com) and [[Hobb]].",
    "- one\n- two\n  - nested",
    "1. one\n   - **ash** elm\n   - fir\n\n   tail",
    "> - ash\n>   - elm\n>\n>     oak\n> - fir",
    "- [ ] task\n- [x] done",
    "- loose\n\n  second paragraph",
    "1. first\n2. second",
    "> A quote\n> goes on\n>\n> and a second",
    "| Name | HP |\n| --- | --- |\n| Wolf | 11 |",
    "```\nlet x = 1;\n\nlet y = 2;\n```",
    "```\nan unclosed fence",
    "<!-- an unclosed comment\n\nstill the comment",
    "---",
    "![[Other note#Heading]]",
    "Ünïcödé 漢字 and a die 🎲.",
    "    indented code\n\n    more code",
    "<div>\nhtml\n</div>",
    "Setext\n======",
    "",
    "   ",
];

const PIECES: &[&str] = &[
    "word",
    "Ünï",
    " ",
    "*",
    "**",
    "***",
    "~~",
    "\n",
    "\n\n",
    "- ",
    "9) ",
    "> ",
    "\t",
    "[x] ",
    "# ",
    "```",
    "`c d`",
    "%%",
    "D&amp;D",
    r"\[map\]",
    "<!-- x -->",
    "[[A|b]]",
    "![[x]]",
    "[t][r]",
    "\n\n[r]: u",
    "[the ford](ferry.md \"High road\")",
    "<https://x.org>",
    "[^n]\n\n[^n]: note",
    "\n> [^n]: Hob\n> \"the smith\"",
    "\n[o]: ",
    "\n===",
    "\n\n    x",
    "\n| A | B |\n|---|---|\n",
];

pub fn note() -> impl Strategy<Value = String> {
    let gap = prop::sample::select(&["\n", "\n\n", "\n\n\n", "\n \n"][..]);
    let blocks = prop::collection::vec((prop::sample::select(BLOCKS), gap), 0..12);
    (0..3usize, blocks, any::<bool>()).prop_map(|(lead, blocks, end)| {
        let blocks: String = blocks.into_iter().flat_map(<[&str; 2]>::from).collect();
        let text = "\n".repeat(lead) + &blocks;
        let trimmed = text.trim_end_matches('\n').len();
        text[..if end { text.len() } else { trimmed }].to_owned()
    })
}

/// Whole notes, and pieces in any order.
pub fn any_words() -> impl Strategy<Value = String> {
    let pieces = prop::collection::vec(prop::sample::select(PIECES), 0..18);
    prop_oneof![note(), pieces.prop_map(|pieces| pieces.concat())]
}

/// A character boundary of `text`, from a number.
pub fn boundary(text: &str, pick: usize) -> usize {
    super::floor_boundary(text, pick % (text.len() + 1))
}
