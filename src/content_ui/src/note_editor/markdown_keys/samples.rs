//! Words for the Markdown keys' tests, in this crate and in the editor's: notes and short
//! words full of the marks the keys meet (the reviews of PR 993 built most of them). Both test suites use the same generators.
use proptest::prelude::*;

/// The pieces a note is made of, with the gaps between them.
pub const PIECES: &[&str] = &[
    "# Wolves at the ford",
    "## Tonight",
    "### Minor",
    "#### Small heading",
    "The party rode east.",
    "A **strong** word, an *italic* one, a [link](https://example.com) and [[Hobb]].",
    "- one\n- two\n  - nested",
    "- [ ] task\n- [x] done",
    "- loose\n\n  second paragraph",
    "1. first\n2. second",
    "> A quote\n> goes on\n>\n> and a second",
    "| Name | HP |\n| --- | --- |\n| Wolf | 11 |",
    "```\nlet x = 1;\n\nlet y = 2;\n```",
    "```\nan unclosed fence",
    "<!-- splat:check journey=j-1 at=12 sum=9f3a -->",
    "<!-- an unclosed comment\n\nstill the comment",
    "---",
    "![[Other note#Heading]]",
    "Ünïcödé 漢字 and a die 🎲.",
    "    indented code\n\n    more code",
    "<div>\nhtml\n</div>",
    "Setext\n======",
    "Maple roots\nand alder bark",
    "",
    "   ",
];

pub const GAPS: &[&str] = &["\n", "\n\n", "\n\n\n", "\n \n", "\n\n\n\n"];

/// Short words full of `*` runs, blanks, line breaks and block marks: where the two mark keys
/// meet each other's marks.
pub const STARRY: &[&str] = &[
    "word",
    "Ünï",
    " ",
    "*",
    "**",
    "***",
    "\n",
    "\n\n",
    "- ",
    "> ",
    "# ",
    "`c`",
    "<!-- x -->",
];

/// Short words full of list and quote marks, tab and space indents, task boxes and fences:
/// where Enter meets nested lists as Obsidian writes them.
pub const LISTY: &[&str] = &[
    "- ",
    "* ",
    "+ ",
    "1. ",
    "9) ",
    "999999999. ",
    "> ",
    "\t",
    "  ",
    "[ ] ",
    "[x] ",
    "ash",
    "Ünï",
    "```",
    "# ",
    "<!-- c -->",
    "\n",
    "\n",
    "\n\n",
    // Links of every kind, setext underlines, code, tables and definitions below an item.
    "[[A|b]]",
    "[[a]]",
    "![[x]]",
    "[t][r]",
    "\n\n[r]: u",
    "[the ford](ferry.md)",
    "<https://x.org>",
    "[^n]",
    "\n\n[^n]: note",
    "\n---",
    "\n===",
    "\n    x",
    "\n\n    x",
    "> [!note]",
    "`c d`",
    "\n| A | B |\n|---|---|",
    "\n\n  Second paragraph.",
];

/// Layouts: a lead, a marker, words and what follows them.
pub const LEADS: &[&str] = &[
    "",
    "A map.\n",
    "- First\n\n",
    "> ",
    "- First\n\t",
    "- First\n  > ",
];
pub const MARKERS: &[&str] = &["- ", "* ", "5. ", "9) ", "- [x] ", "> ", ">", ""];
pub const WORDS: &[&str] = &[
    "D&amp;D",
    "R&#233;ed",
    "A&nbsp;map",
    r"the \* token",
    r"\[map\]",
    "~~route~~",
    "*old **map** here*",
    "see [map](ferry.md \"High road\")",
    "![Ford](ford.png \"the crossing\")",
    "[[Ford#Gate|north gate]]",
    "![[map.png|small]]",
    "~~[a](boat)~~",
    "<!-- a -->",
    "> [!note]",
    "Fireball",
    "**Fireball**",
    "*The keep* ([image](https://a/map.png))",
    "Cast [[Fireball|the blast]] now.",
    "Élf 漢字",
    "[ford][ref]",
    "[[Ford|bridge]]",
    "[^trip]",
    "`1.`",
    "# Ferry",
    "line  ",
    "a # tower",
    "²",
    "[the ford](ferry.md)",
    "a **torch** b",
];
pub const FOLLOWS: &[&str] = &[
    "",
    "\n",
    "\n\n- Next",
    "\n\n  Second paragraph.",
    "\n\n    Bring a **torch**.",
    "\n  ---",
    "\n  ===",
    "\n---",
    "\n# Gate",
    "\n\n[ref]: ferry.md",
    "\n\n[^trip]: note",
    "\n\n   ```\n   map\n   ```",
    "\n  | A | B |\n  |---|---|\n  | 1 | 2 |",
    "\n\n    | Road | Cost |\n    |---|---|",
    "\n|:---|---:|\n|a|b|",
    "\n [ref]: ford.md \"First\"\n [ref]: camp.md \"Second\"",
    "\n\n  ~~~~spell\n  2d6\n  ~~~~",
    "  \n  follows",
    "\\\n  follows",
    "\n1. Go south",
    "\n\n| Roll | Effect |\n|---|---|\n| 1 | Miss |",
];

/// A note: leading blank lines, pieces with gaps between, and a last newline or none.
pub fn note() -> impl Strategy<Value = String> {
    (
        0..3usize,
        prop::collection::vec((0..PIECES.len(), 0..GAPS.len()), 0..12),
        any::<bool>(),
    )
        .prop_map(|(lead, parts, last_newline)| {
            let mut text = "\n".repeat(lead);
            for (piece, gap) in parts {
                text.push_str(PIECES[piece]);
                text.push_str(GAPS[gap]);
            }
            if !last_newline {
                while text.ends_with('\n') {
                    text.pop();
                }
            }
            text
        })
}

/// A character boundary of `text`, from a number.
pub fn boundary(text: &str, pick: usize) -> usize {
    let bounds: Vec<usize> = (0..=text.len())
        .filter(|at| text.is_char_boundary(*at))
        .collect();
    bounds[pick % bounds.len()]
}

/// Words from `pieces`: up to `len` of them, in any order.
fn words_of(pieces: &'static [&'static str], len: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(0..pieces.len(), 0..len)
        .prop_map(move |picks| picks.into_iter().map(|pick| pieces[pick]).collect())
}

pub fn starry() -> impl Strategy<Value = String> {
    words_of(STARRY, 16)
}

pub fn listy() -> impl Strategy<Value = String> {
    words_of(LISTY, 18)
}

/// A lead, a marker, words and what follows them (`samples`).
pub fn layouts() -> impl Strategy<Value = String> {
    (
        prop::sample::select(LEADS),
        prop::sample::select(MARKERS),
        prop::sample::select(WORDS),
        prop::sample::select(FOLLOWS),
    )
        .prop_map(|(lead, marker, words, follow)| format!("{lead}{marker}{words}{follow}"))
}

/// A selection end from a number: any character boundary, or (`aimed`) one at a byte where
/// markup is (a link's brackets and target, a table's bars, a setext underline, a code span).
pub fn spot(source: &str, pick: usize, aimed: bool) -> usize {
    let marks: Vec<usize> = source
        .char_indices()
        .filter(|(_, c)| "[]()|-=`*!>\\&;#~\n".contains(*c))
        .map(|(at, _)| at)
        .collect();
    if aimed && !marks.is_empty() {
        marks[pick % marks.len()]
    } else {
        boundary(source, pick)
    }
}

/// How many cases each property runs: `MARKDOWN_KEYS_CASES`, else 4,096.
pub fn cases() -> u32 {
    std::env::var("MARKDOWN_KEYS_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(4096)
}
