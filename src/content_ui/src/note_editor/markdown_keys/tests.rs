use super::super::tests::{boundary, note};
use super::*;
use proptest::prelude::*;

/// Words from `pieces`: up to `len` of them, in any order.
fn words_of(pieces: &'static [&'static str], len: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(0..pieces.len(), 0..len)
        .prop_map(move |picks| picks.into_iter().map(|pick| pieces[pick]).collect())
}

fn starry() -> impl Strategy<Value = String> {
    words_of(samples::STARRY, 16)
}

fn listy() -> impl Strategy<Value = String> {
    words_of(samples::LISTY, 18)
}

/// A lead, a marker, words and what follows them (`samples`).
fn layouts() -> impl Strategy<Value = String> {
    (
        prop::sample::select(samples::LEADS),
        prop::sample::select(samples::MARKERS),
        prop::sample::select(samples::WORDS),
        prop::sample::select(samples::FOLLOWS),
    )
        .prop_map(|(lead, marker, words, follow)| format!("{lead}{marker}{words}{follow}"))
}

/// A selection end from a number: any character boundary, or (`aimed`) one at a byte where
/// markup is (a link's brackets and target, a table's bars, a setext underline, a code span).
fn spot(source: &str, pick: usize, aimed: bool) -> usize {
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
fn cases() -> u32 {
    std::env::var("MARKDOWN_KEYS_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(4096)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases()))]

    /// `select_drawn` grows a range so it cuts nothing the Reader draws: it holds the range,
    /// each inline pair's two marks or neither, each table row whole or not at all at its ends,
    /// each HTML block whole at its ends; and a second time changes nothing. The oracle is a
    /// parse of its own (`drawn_constructs`).
    #[test]
    fn select_drawn_cuts_no_construct(
        source in prop_oneof![note(), starry(), listy(), layouts()],
        picks in (any::<usize>(), any::<usize>()),
        aimed in any::<bool>(),
    ) {
        let (a, b) = (spot(&source, picks.0, aimed), spot(&source, picks.1, aimed));
        let range = a.min(b)..a.max(b);
        let grown = select_drawn(&source, range.clone(), &[]);
        prop_assert!(grown.start <= range.start && range.end <= grown.end, "{:?} holds {:?}", grown, range);
        prop_assert!(source.is_char_boundary(grown.start) && source.is_char_boundary(grown.end));
        if let Err(fault) = cuts_nothing(&source, &grown) {
            prop_assert!(false, "{:?} in {:?} from {:?}: {}", grown, source, range, fault);
        }
        prop_assert_eq!(select_drawn(&source, grown.clone(), &[]), grown);
    }
}

/// The oracle's own parse of what the Reader draws: each inline pair's marks (its bytes before
/// and after what it holds), each table's and each HTML block's bytes (to their last byte that
/// is not blank).
#[allow(clippy::type_complexity)]
fn drawn_constructs(
    source: &str,
) -> (
    Vec<(Range<usize>, Range<usize>)>,
    Vec<Range<usize>>,
    Vec<Range<usize>>,
) {
    use pulldown_cmark::{Event, Tag};
    let events: Vec<_> = crate::note_editor::parse(source).collect();
    let paired = |tag: &Tag| {
        matches!(
            tag,
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
        )
    };
    let trimmed =
        |range: &Range<usize>| range.start..range.start + source[range.clone()].trim_end().len();
    let (mut marks, mut tables, mut html) = (Vec::new(), Vec::new(), Vec::new());
    for (n, (event, range)) in events.iter().enumerate() {
        match event {
            Event::Start(tag) if paired(tag) => {
                // Its end is the first end at its depth after it.
                let mut depth = 0;
                let mut inner: Option<Range<usize>> = None;
                for (event, within) in &events[n + 1..] {
                    match event {
                        Event::Start(_) => depth += 1,
                        Event::End(_) if depth == 0 => break,
                        Event::End(_) => depth -= 1,
                        _ => {}
                    }
                    inner = Some(inner.map_or(within.clone(), |inner| {
                        inner.start.min(within.start)..inner.end.max(within.end)
                    }));
                }
                let inner = inner.unwrap_or(range.end..range.end);
                marks.push((range.start..inner.start, inner.end..range.end));
            }
            Event::Code(_) => {
                let code = &source[range.clone()];
                let open = code.len() - code.trim_start_matches('`').len();
                let close = code.len() - code.trim_end_matches('`').len();
                let close = close.min(code.len() - open);
                marks.push((
                    range.start..range.start + open,
                    range.end - close..range.end,
                ));
            }
            Event::Start(Tag::Table(_)) => tables.push(trimmed(range)),
            Event::Start(Tag::HtmlBlock) => html.push(trimmed(range)),
            _ => {}
        }
    }
    (marks, tables, html)
}

/// Whether `range` cuts nothing the Reader draws (`drawn_constructs`), else what it cuts.
fn cuts_nothing(source: &str, range: &Range<usize>) -> Result<(), String> {
    if range.is_empty() {
        return Ok(());
    }
    let (marks, tables, html) = drawn_constructs(source);
    let meets = |part: &Range<usize>| part.start < range.end && range.start < part.end;
    for (open, close) in &marks {
        if (meets(open) || meets(close)) && !(range.start <= open.start && close.end <= range.end) {
            return Err(format!("it holds one mark of the pair {open:?}, {close:?}"));
        }
    }
    let inside = |at: usize, block: &Range<usize>| block.start < at && at < block.end;
    for block in &html {
        if inside(range.start, block) || inside(range.end, block) {
            return Err(format!("an end inside the HTML block {block:?}"));
        }
    }
    for table in &tables {
        for at in [range.start, range.end] {
            if !inside(at, table) {
                continue;
            }
            let start = source[..at]
                .rfind('\n')
                .map_or(0, |n| n + 1)
                .max(table.start);
            let end = source[at..]
                .find('\n')
                .map_or(source.len(), |n| at + n)
                .min(table.end);
            if start < at && at < end {
                return Err(format!("an end inside the table row {start}..{end}"));
            }
        }
    }
    Ok(())
}

/// `select_drawn_cuts_no_construct` on fixed notes with every kind of pair (nested emphasis,
/// links of each form, an image in a link, footnotes, a task list, a table, an HTML block), at
/// every range: the review's cases.
#[test]
fn select_drawn_cuts_no_construct_in_fixed_notes() {
    let cases = [
        "Before ***deep [map](url) text*** after",
        "Before *line breaks\nwith [map][path] here* after\n\n[path]: /dest",
        "Meet [[Reed Ferry|the ferry]] before noon.",
        "A [![boat](boat.png)](/boats) and `x ** y` here.",
        "A [^point] and [map][ferry].\n\n[^point]: words\n\n[ferry]: /path",
        "# Oak\n\n- [ ] Go\n\n> Cross the river",
        "| Header |\n|---|\n| ~~map~~ |",
        "Before\n\n<div>\nwords\n</div>\n\nAfter",
    ];
    for words in cases {
        for start in 0..=words.len() {
            for end in start..=words.len() {
                let grown = select_drawn(words, start..end, &[]);
                assert!(grown.start <= start && end <= grown.end);
                assert_eq!(select_drawn(words, grown.clone(), &[]), grown);
                assert_eq!(
                    cuts_nothing(words, &grown),
                    Ok(()),
                    "{words:?} {start}..{end}"
                );
            }
        }
    }
}

#[test]
fn a_url_over_words_links_them() {
    let link = |words: &str, selected: &str, pasted: &str| {
        let start = words.find(selected).unwrap();
        link_over(words, start..start + selected.len(), false, pasted).map(|proposal| {
            let Edit::Replace { range, text, .. } = proposal.edit else {
                unreachable!("a link is one replace");
            };
            let mut words = words.to_owned();
            words.replace_range(range, &text);
            words
        })
    };
    let url = "https://example.com/gate";
    assert_eq!(
        link("The old gate.", "old gate", url).as_deref(),
        Some("The [old gate](https://example.com/gate).")
    );
    // A bracket in the URL: angle brackets keep the link whole.
    assert_eq!(
        link("The gate.", "gate", " https://w.example/Gate_(ruin) ").as_deref(),
        Some("The [gate](<https://w.example/Gate_(ruin)>).")
    );
    // Not a link: no address, words around the address, no selection, a line break, a code
    // block.
    assert_eq!(link("The gate.", "gate", "gate notes"), None);
    assert_eq!(link("The gate.", "gate", "see https://example.com"), None);
    assert!(link_over("The gate.", 4..4, false, url).is_none());
    // Only an address the Reader follows: a mail address, a capital scheme or an angle
    // bracket is pasted as text; a selection in a comment stays words.
    assert_eq!(link("The gate.", "gate", "mailto:dm@example.com"), None);
    assert_eq!(link("The gate.", "gate", "HTTPS://example.com"), None);
    assert_eq!(link("The gate.", "gate", "https://example.com/<a>"), None);
    assert_eq!(link("A %% secret gate %% here.", "gate", url), None);
    assert!(link("A %% secret %% gate here.", "gate", url).is_some());
    // Unicode text is pasted as text, with a selection or none (its ninth byte is inside a
    // character).
    assert_eq!(link("The gate.", "gate", "日本語"), None);
    assert!(link_over("The gate.", 4..4, false, "日本語").is_none());
    assert_eq!(link("Café 🐉 gate.", "Café 🐉", "日本語のurl"), None);
    assert_eq!(link("The\ngate.", "The\ngate", url), None);
    assert_eq!(link("```\nthe gate\n```", "the gate", url), None);
}
