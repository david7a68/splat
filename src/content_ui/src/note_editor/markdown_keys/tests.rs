use super::super::tests::{boundary, note};
use super::*;
use proptest::prelude::*;

/// Words with the selection shown in them: `‸` is a caret, `«` and `»` a selection's start and
/// end.
fn marked(shown: &str) -> (String, Range<usize>) {
    if let Some(at) = shown.find('‸') {
        return (shown.replacen('‸', "", 1), at..at);
    }
    let start = shown.find('«').expect("a caret or a selection");
    let words = shown.replacen('«', "", 1);
    let end = words.find('»').expect("the selection's end");
    (words.replacen('»', "", 1), start..end)
}

/// `words` with `selection` shown in them, as `marked` reads them.
fn shown(words: &str, selection: Range<usize>) -> String {
    if selection.is_empty() {
        return format!(
            "{}‸{}",
            &words[..selection.start],
            &words[selection.start..]
        );
    }
    format!(
        "{}«{}»{}",
        &words[..selection.start],
        &words[selection.clone()],
        &words[selection.end..]
    )
}

/// The words and selection after `key`, shown; `None` when its rule does not apply.
fn press(key: MarkdownKey, before: &str) -> Option<String> {
    let (mut words, selection) = marked(before);
    let Edit::Replace {
        range,
        text,
        before: was,
        after,
        joining,
    } = markdown_key(key, &words, selection.clone(), false)?
    else {
        panic!("a key's rule gives a replace");
    };
    assert_eq!(
        was.range(),
        selection,
        "the edit states the selection before it"
    );
    assert_eq!(joining, Joining::Alone, "the key is a step of its own");
    let source = words.clone();
    words.replace_range(range.clone(), &text);
    if key == MarkdownKey::Enter
        && let Err(fault) = reader_agrees(&source, selection, range, &text, &words)
    {
        panic!("Enter on {before:?}: {fault}");
    }
    Some(shown(&words, after.range()))
}

/// The Reader's list items (the line its marker is on, how deep in lists it is), and the
/// kinds of the blocks that start before each byte, read from the parse here apart from the
/// rule's own reading.
struct Drawn {
    items: Vec<(usize, usize)>,
    blocks: Vec<(usize, pulldown_cmark::TagEnd)>,
}

fn drawn(words: &str) -> Drawn {
    use pulldown_cmark::{Event, Parser, TagEnd};
    let line_of = |at: usize| words[..at].matches('\n').count();
    let mut items = Vec::new();
    let mut blocks = Vec::new();
    let mut open: Vec<TagEnd> = Vec::new();
    for (event, range) in
        Parser::new_ext(words, crate::note_editor::READER_OPTIONS).into_offset_iter()
    {
        match event {
            Event::Start(tag) => {
                let end = tag.to_end();
                let lists = open
                    .iter()
                    .filter(|tag| matches!(tag, TagEnd::List(_)))
                    .count();
                // An item's range can start at the blanks and quote marks before its marker,
                // or at the line break before those.
                let marker = range.start
                    + words.as_bytes()[range.clone()]
                        .iter()
                        .take_while(|b| b" \t\n>".contains(b))
                        .count();
                if end == TagEnd::Item {
                    items.push((line_of(marker), lists));
                }
                // A paragraph in an item is the item's: a loose list has one, a tight one none.
                let in_item = open.last() == Some(&TagEnd::Item);
                let block = matches!(
                    end,
                    TagEnd::Paragraph
                        | TagEnd::Heading(_)
                        | TagEnd::BlockQuote(_)
                        | TagEnd::CodeBlock
                        | TagEnd::HtmlBlock
                        | TagEnd::List(_)
                        | TagEnd::Item
                        | TagEnd::Table
                );
                if block && (end != TagEnd::Paragraph || !in_item) {
                    let start = if end == TagEnd::Item {
                        marker
                    } else {
                        range.start
                    };
                    blocks.push((start, end));
                }
                open.push(end);
            }
            Event::End(_) => {
                open.pop();
            }
            _ => {}
        }
    }
    Drawn { items, blocks }
}

/// Whether the Reader agrees with Enter's edit (`range` became `text`, the caret was at
/// `selection`): the caret's line went on as one more item in the same list at the same depth
/// (a quote line: the same items), or its empty item went (one item fewer, or one level out);
/// and no block that starts before the caret's line changed kind.
fn reader_agrees(
    before: &str,
    selection: Range<usize>,
    range: Range<usize>,
    text: &str,
    after: &str,
) -> Result<(), String> {
    let (old, new) = (drawn(before), drawn(after));
    let start = line_start(before, selection.start);
    let line = before[..start].matches('\n').count();
    let earlier = |drawn: &Drawn| -> Vec<_> {
        drawn
            .blocks
            .iter()
            .filter(|(at, _)| *at < start)
            .copied()
            .collect()
    };
    if earlier(&old) != earlier(&new) {
        return Err(format!(
            "a block before the caret's line changed kind: {before:?} became {after:?}"
        ));
    }
    // The innermost item whose marker is on the caret's line.
    let here = old
        .items
        .iter()
        .filter(|(at, _)| *at == line)
        .max_by_key(|(_, depth)| *depth)
        .copied();
    let mut expected: Vec<(usize, usize)>;
    if let Some(new_line) = text.strip_prefix('\n') {
        // The items below one line down; and with a list marker on the new line, one more item
        // there, at the depth of the caret's line's item (a quote's marks alone: none).
        expected = old
            .items
            .iter()
            .map(|&(at, depth)| (if at > line { at + 1 } else { at }, depth))
            .collect();
        if new_line.contains(|c: char| !matches!(c, ' ' | '\t' | '>')) {
            let Some((_, depth)) = here else {
                return Err(format!(
                    "a list marker on a line after no item: {before:?} → {after:?}"
                ));
            };
            expected.push((line + 1, depth));
        }
        expected.sort_unstable();
        let mut got = new.items.clone();
        got.sort_unstable();
        if got != expected {
            return Err(format!(
                "the Reader's items after {before:?} → {after:?}: {got:?}, expected {expected:?}"
            ));
        }
    } else {
        if range != (start..line_end(before, selection.start)) {
            return Err(format!(
                "an empty line's Enter rewrites the line: {range:?}"
            ));
        }
        let mut got = new.items.clone();
        got.sort_unstable();
        let mut others = old.items.clone();
        if let Some(position) = others.iter().position(|item| Some(*item) == here) {
            others.remove(position);
        }
        let gone = {
            let mut gone = others.clone();
            gone.sort_unstable();
            gone
        };
        let out = here.filter(|(_, depth)| *depth > 1).map(|(at, depth)| {
            let mut out = others.clone();
            out.push((at, depth - 1));
            out.sort_unstable();
            out
        });
        if got != gone && Some(&got) != out.as_ref() {
            return Err(format!(
                "the Reader's items after {before:?} → {after:?}: {got:?}, expected {gone:?} or {out:?}"
            ));
        }
    }
    Ok(())
}

/// A: Enter. `None`: Enter is a plain line break, as without the rule.
#[test]
fn enter_goes_on_with_a_list_a_task_list_and_a_quote() {
    #[rustfmt::skip]
    let table: &[(&str, Option<&str>)] = &[
        // A1: the line splits at the caret, and the new line has the same marks.
        ("- one‸", Some("- one\n- ‸")),
        ("- one‸\n", Some("- one\n- ‸\n")),
        ("- o‸ne", Some("- o\n- ‸ne")),
        ("- ‸one", Some("- \n- ‸one")),
        ("* one‸", Some("* one\n* ‸")),
        ("+ one‸", Some("+ one\n+ ‸")),
        ("-   wide gap‸", Some("-   wide gap\n-   ‸")),
        ("1. one‸", Some("1. one\n2. ‸")),
        ("9) nine‸", Some("9) nine\n10) ‸")),
        // A6: the numbers below are not renumbered.
        ("3) three‸\n4) four", Some("3) three\n4) ‸\n4) four")),
        ("- [ ] task‸", Some("- [ ] task\n- [ ] ‸")),
        ("- [x] done‸", Some("- [x] done\n- [ ] ‸")),
        ("- [X] do‸ne", Some("- [X] do\n- [ ] ‸ne")),
        ("> quote‸", Some("> quote\n> ‸")),
        ("> a‸\n> b", Some("> a\n> ‸\n> b")),
        ("> # Title‸", Some("> # Title\n> ‸")),
        ("> - [ ] task‸", Some("> - [ ] task\n> - [ ] ‸")),
        ("> > deep‸", Some("> > deep\n> > ‸")),
        ("- a\n  - b\n    - c‸", Some("- a\n  - b\n    - c\n    - ‸")),
        ("- Ünï‸cödé 漢字", Some("- Ünï\n- ‸cödé 漢字")),
        // A selection on the line is replaced first.
        ("- on«e tw»o", Some("- on\n- ‸o")),
        ("1. «one»\n", Some("‸\n")),
        // A2: no words after the marks: they go, the caret stays on the line.
        ("- ‸", Some("‸")),
        ("-‸", Some("‸")),
        ("- one\n- ‸", Some("- one\n‸")),
        ("- one\n- ‸\n- three", Some("- one\n‸\n- three")),
        ("- [ ] ‸", Some("‸")),
        ("- [ ] task\n- [ ]   ‸", Some("- [ ] task\n‸")),
        ("> quote\n> ‸", Some("> quote\n‸")),
        ("> - [ ] task\n> - [ ] ‸", Some("> - [ ] task\n‸")),
        // A2: a nested item moves out one level, to the marker of the item above it.
        ("- a\n  - b\n  - ‸", Some("- a\n  - b\n- ‸")),
        ("- a\n  - [ ] b\n  - [ ] ‸", Some("- a\n  - [ ] b\n- [ ] ‸")),
        ("1. a\n   - b\n   - ‸", Some("1. a\n   - b\n2. ‸")),
        ("> * a\n>   - b\n>   - ‸", Some("> * a\n>   - b\n> * ‸")),
        ("- a\n\n  more of a\n\n  - ‸", Some("- a\n\n  more of a\n\n- ‸")),
        // The parent is the parse's, past its continuation paragraph.
        ("- Elm\n  North path.\n\n    + Gate\n    + ‸", Some("- Elm\n  North path.\n\n    + Gate\n- ‸")),
        // Tab indents (Obsidian writes nested lists with tabs), each bullet.
        ("- ash\n\t+ birch‸", Some("- ash\n\t+ birch\n\t+ ‸")),
        ("* ash\n\t- birch‸", Some("* ash\n\t- birch\n\t- ‸")),
        ("+ ash\n\t* birch‸\n", Some("+ ash\n\t* birch\n\t* ‸\n")),
        ("- ash\n\t+ birch\n\t+ ‸", Some("- ash\n\t+ birch\n- ‸")),
        ("- ash\n\t+ birch\n\t\t* fir\n\t\t* ‸", Some("- ash\n\t+ birch\n\t\t* fir\n\t+ ‸")),
        ("9. óak‸", Some("9. óak\n10. ‸")),
        (">moss‸", Some(">moss\n>‸")),
        ("- ash\n  > - [X] é‸", Some("- ash\n  > - [X] é\n  > - [ ] ‸")),
        ("- > ash‸", Some("- > ash\n  > ‸")),
        // An empty item right under words is a heading's underline (or words) to the Reader,
        // not an item: Enter is the line break.
        ("- a\n  - ‸", None),
        ("- a\n  - b\n    - ‸", None),
        ("1. a\n   - ‸", None),
        ("Words\n- ‸", None),
        // An empty item would turn the words above into a heading, or stay words.
        ("Pond\n- ‸fish", None),
        ("Pond\n1. ‸fish", None),
        // The new empty item would take the deeper list below out of its item.
        ("- - ash‸\n\n\t* fir", None),
        // A marker of ten digits is no marker to the Reader.
        ("999999999. reed‸", None),
        // A3: the caret in front of or inside the marks.
        ("‸- one", None),
        ("-‸ one", None),
        ("- [‸ ] task", None),
        (">‸ quote", None),
        // No marks: a line with words, a line with only blanks, an empty note.
        ("plain words‸", None),
        ("   ‸", None),
        ("‸", None),
        // A list marker counts only where the parse starts an item.
        ("foo\n2. bar‸", None),
        ("- - -‸", None),
        // A selection past the line.
        ("- «one\n- two»", None),
        // A4: code, tables, HTML and comments; a fence not closed yet runs to the end.
        ("```\n- one‸\n```", None),
        ("- ```‸", None),
        ("- ```\n  - ‸", None),
        ("```\nfoo\n  - ‸", None),
        ("> ```\n> - x‸", None),
        ("    - one‸", None),
        ("| - a‸ | b |\n| --- | --- |", None),
        ("<div>\n- one‸\n</div>", None),
        ("<!-- - one‸ -->", None),
        ("- a <!-- ‸ --> b", None),
    ];
    for (before, after) in table {
        assert_eq!(
            press(MarkdownKey::Enter, before).as_deref(),
            *after,
            "Enter on {before:?}"
        );
    }
}

/// B: Ctrl+B (`Strong`) and Ctrl+I (`Emphasis`). `None`: the key does nothing.
#[test]
fn strong_and_emphasis_toggle_around_the_words() {
    use MarkdownKey::{Emphasis, Strong};
    #[rustfmt::skip]
    let table: &[(MarkdownKey, &str, Option<&str>)] = &[
        // B1: marks around the words, the selection on the same words.
        (Strong, "a «word» b", Some("a **«word»** b")),
        (Emphasis, "a «word» b", Some("a *«word»* b")),
        (Strong, "«two words»", Some("**«two words»**")),
        (Strong, "«漢字»", Some("**«漢字»**")),
        // Blanks at the ends stay outside the marks.
        (Strong, "a« word »b", Some("a« **word** »b")),
        (Strong, "a «word »b", Some("a **«word** »b")),
        // A list item's, a task's, a heading's and a quote's marks stay in front.
        (Strong, "- «one»", Some("- **«one»**")),
        (Strong, "«- [ ] task»", Some("«- [ ] **task»**")),
        (Strong, "# «Title»", Some("# **«Title»**")),
        (Emphasis, "> a «b»", Some("> a *«b»*")),
        (Strong, "> «a\n> b»", Some("> **«a\n> b»**")),
        // B1: wrapped (the marks just outside, or its first and last characters): they go.
        (Strong, "a **«word»** b", Some("a «word» b")),
        (Strong, "a «**word**» b", Some("a «word» b")),
        (Emphasis, "a *«word»* b", Some("a «word» b")),
        // B4: `*` and `**` are not confused.
        (Emphasis, "**«word»**", Some("***«word»***")),
        (Emphasis, "***«word»***", Some("**«word»**")),
        (Strong, "***«word»***", Some("*«word»*")),
        (Strong, "*«word»*", Some("***«word»***")),
        // B2: no selection: a pair, the caret between; an empty pair goes.
        (Strong, "a ‸b", Some("a **‸**b")),
        (Strong, "a **‸**b", Some("a ‸b")),
        (Emphasis, "a ‸b", Some("a *‸*b")),
        (Emphasis, "a *‸*b", Some("a ‸b")),
        (Emphasis, "a **‸**b", Some("a ***‸***b")),
        (Strong, "‸", Some("**‸**")),
        (Strong, "- ‸", Some("- **‸**")),
        (Strong, "‸- one", None),
        // Nothing to wrap: blanks only, or marks only.
        (Strong, "a« »b", None),
        (Strong, "«**»", None),
        (Strong, "a «** b»", None),
        (Strong, "**«- **»", None),
        // A lone star under words is words to the parse, not a list marker.
        (Emphasis, "Ünï \n*‸**", Some("Ünï \n‸*")),
        (Emphasis, "‸*", Some("*‸**")),
        (Emphasis, "Ünï \n‸*", Some("Ünï \n*‸**")),
        // B5: more than one block, code, a table, HTML, a comment.
        (Strong, "«a\n\nb»", None),
        (Strong, "- «a\n- b»", None),
        (Strong, "- «ash\n\t+ birch»", None),
        (Emphasis, "* «ash\n\t- birch»", None),
        (Strong, "+ «ash\n\t* birch»", None),
        (Strong, "- «ash»\n\t+ birch", Some("- **«ash»**\n\t+ birch")),
        (Emphasis, "- ash\n\t+ «birch»", Some("- ash\n\t+ *«birch»*")),
        (Strong, "- Elm\n  «North» path.", Some("- Elm\n  **«North»** path.")),
        (Strong, "Pond\n- «fish»", Some("Pond\n- **«fish»**")),
        (Strong, "```\n«x»\n```", None),
        (Emphasis, "    «code»", None),
        (Strong, "| «a» | b |\n| --- | --- |", None),
        (Strong, "<div>\n«x»\n</div>", None),
        (Strong, "<!-- «x» -->", None),
        (Strong, "a <!-- «x» --> b", None),
        // Taking the marks away would leave a list marker: the key could not put them back.
        (Emphasis, "«*- a*»", None),
        (Emphasis, "*‸* - ", None),
        // The parse would read the pair as part of the comment.
        (Emphasis, "- <!-- x -->‸", None),
        // An unclosed fence runs to the note's end: the pair would be code.
        (Strong, "```\ncode\n‸", None),
        (Strong, "- ```\n  ‸", None),
        (Emphasis, "```\n«code»", None),
        (Strong, "---‸", None),
        // An empty pair alone on its line is a rule to the parse; its key still takes it.
        (Strong, "**‸**", Some("‸")),
        (Emphasis, "*‸**", Some("‸*")),
        (Emphasis, "**‸**", Some("***‸***")),
        (Strong, "* ‸", Some("* **‸**")),
        (Emphasis, "*** ‸", None),
    ];
    for (key, before, after) in table {
        assert_eq!(
            press(*key, before).as_deref(),
            *after,
            "{key:?} on {before:?}"
        );
    }
}

/// The edit `key` makes on `words` and `selection`, applied: the words and the selection after.
fn apply(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<(String, Edit)> {
    let edit = markdown_key(key, words, selection, reversed)?;
    let Edit::Replace { range, text, .. } = &edit else {
        panic!("a key's rule gives a replace");
    };
    let mut after = words.to_owned();
    after.replace_range(range.clone(), text);
    Some((after, edit))
}

/// Short words full of `*` runs, blanks, line breaks and block marks: where the two mark keys
/// meet each other's marks.
fn starry() -> impl Strategy<Value = String> {
    const TOKENS: &[&str] = &[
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
    prop::collection::vec(0..TOKENS.len(), 0..16)
        .prop_map(|picks| picks.into_iter().map(|pick| TOKENS[pick]).collect())
}

/// Short words full of list and quote marks, tab and space indents, task boxes and fences:
/// where Enter meets nested lists as Obsidian writes them.
fn listy() -> impl Strategy<Value = String> {
    const TOKENS: &[&str] = &[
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
    ];
    prop::collection::vec(0..TOKENS.len(), 0..18)
        .prop_map(|picks| picks.into_iter().map(|pick| TOKENS[pick]).collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// B3: Ctrl+B or Ctrl+I twice gives back the exact words; and the exact selection when the
    /// first press put the marks in.
    #[test]
    fn a_mark_key_twice_gives_back_the_words(
        source in prop_oneof![note(), starry(), listy()],
        picks in (any::<usize>(), any::<usize>()),
        reversed in any::<bool>(),
        strong in any::<bool>(),
    ) {
        let key = if strong { MarkdownKey::Strong } else { MarkdownKey::Emphasis };
        let (a, b) = (boundary(&source, picks.0), boundary(&source, picks.1));
        let selection = a.min(b)..a.max(b);
        if let Some((once, edit)) = apply(key, &source, selection.clone(), reversed) {
            let after = edit.after().expect("a replace states its selection");
            prop_assert!(once.is_char_boundary(after.anchor.get()));
            prop_assert!(once.is_char_boundary(after.head.get()));
            let (twice, again) = apply(key, &once, after.range(), after.reversed())
                .expect("the second press acts where the first did");
            prop_assert_eq!(&twice, &source, "twice gives back the words");
            if once.len() > source.len() {
                let back = again.after().expect("a replace states its selection");
                prop_assert_eq!(back.range(), selection.clone(), "twice gives back the selection");
                prop_assert_eq!(
                    back.reversed(),
                    reversed && !selection.is_empty(),
                    "twice gives back the selection's direction"
                );
            }
        }
    }

    /// A: Enter changes only the caret's line, and acts only where the Reader agrees: for every
    /// caret, Enter is the native line break (`None`), or the Reader shows one more item in the
    /// same list at the same depth (an empty item: one fewer, or one level out), and no block
    /// before the caret's line changed kind (`reader_agrees`).
    #[test]
    fn enter_changes_only_the_carets_line(source in prop_oneof![note(), listy()], pick in any::<usize>()) {
        let at = boundary(&source, pick);
        if let Some((after, edit)) = apply(MarkdownKey::Enter, &source, at..at, false) {
            let Edit::Replace { range, text, .. } = edit else { unreachable!() };
            let (start, end) = (line_start(&source, at), line_end(&source, at));
            prop_assert!(start <= range.start && range.end <= end, "inside the caret's line");
            prop_assert_eq!(&after[..range.start], &source[..range.start], "no byte before the line changes");
            prop_assert_eq!(&after[range.start + text.len()..], &source[range.end..], "no byte after the line changes");
            if text.starts_with('\n') {
                prop_assert_eq!(range.clone(), at..at, "A1 puts in a break at the caret");
            } else {
                prop_assert_eq!(range.clone(), start..end, "A2 rewrites the caret's line");
            }
            if let Err(fault) = reader_agrees(&source, at..at, range, &text, &after) {
                prop_assert!(false, "{}", fault);
            }
        }
    }
}
