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
        return Some(format!("the Reader disagrees: {fault}"));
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
                    // A list's and a quote's range can start at the line break before their
                    // marker too.
                    let start =
                        if matches!(end, TagEnd::Item | TagEnd::List(_) | TagEnd::BlockQuote(_)) {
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
        // A new quote line in a paragraph would split it in two: the native break.
        ("> a‸\n> b", None),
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
        // A paragraph below that would become code: words alone, so only the blocks tell.
        ("- Watch‸\n\n    Bring a torch.", None),
        // The reviews' probes (PR 993, two rounds): every concrete input, with what the key does.
        ("99) 塔‸\n", Some("99) 塔\n100) ‸\n")),
        ("99) «塔»\n", Some("‸\n")),
        ("- ash\n  + birch\n    * ‸", None),
        ("- ash\n\t+ birch\n\t\t* ‸", None),
        ("- ash\n\t+ birch‸", Some("- ash\n\t+ birch\n\t+ ‸")),
        ("- Elm\n  North path.\n\n    + Gate\n    + ‸", Some("- Elm\n  North path.\n\n    + Gate\n- ‸")),
        ("- ```‸", None),
        ("- ```\n  - ‸", None),
        (">moss‸", Some(">moss\n>‸")),
        ("- ash\n  > - [X] é‸", Some("- ash\n  > - [X] é\n  > - [ ] ‸")),
        ("‸- reed", None),
        ("-word‸", None),
        ("1.word‸", None),
        ("--‸", None),
        ("* * *‸", None),
        ("Reed\n  2. stem‸", None),
        ("- [« ] r»eed", None),
        ("- r«eed\n- o»ak", None),
        ("- reed‸\n---", Some("- reed\n- ‸\n---")),
        ("Pond\n- ‸fish", None),
        ("Pond\n1. ‸fish", None),
        ("- [x] fish‸", Some("- [x] fish\n- [ ] ‸")),
        ("- item\n  - ‸", None),
        ("999999999. reed‸", None),
        ("9. Watch‸\n\n       ferry toll", None),
        ("- Gate‸\n  ---", None),
        ("- Gate‸\n  ===", None),
        ("- Marked‸\n  [ford]: road.md\n\n[ford]", None),
        ("- Camp‸\n  | Bridge | Ford |\n  |---|---|", None),
        ("- Gate ‸# Tower", None),
        ("- > ‸\n- next", None),
        ("- Write ‸```rust\n- Stone", None),
        ("> guard‸\n---", Some("> guard\n> ‸\n---")),
        ("- First\n\n  second‸\n\n- End", None),
        ("- First  ‸\n  second", None),
        ("- ‸# Gate", None),
        ("- Ford‸\n  # Gate", None),
        ("- Ford‸\n  > Open", None),
        ("- Ford‸\n  ```\n  hi\n  ```", None),
        ("- \t\tBridge‸", None),
        ("- item\n  > [!note]‸", Some("- item\n  > [!note]\n  > ‸")),
        ("9) «drag»on\n10) next", Some("9) \n10) ‸on\n10) next")),
        ("- Map‸\n  [x] Done", None),
        ("- Map‸\n  [ ] Next", None),
        ("- Map‸\n  [map]: camp\n\nSee [map]", None),
        ("- Watch‸\n\n    Bring a **torch**.", None),
        ("1. Watch‸\n\n    Bring a **torch**.", None),
        ("- Ford‸\n\n    # Gate", None),
        ("- Camp‸\n\n    | Road | Cost |\n    |---|---|", None),
        ("- Campsite‸\n\n    [map]: https://example.org/camp\n\nSee [map].", None),
        ("- Mark ‸[x] Searched", None),
        ("- Map‸\n\n      pay 2 gp", None),
        ("- abc‸[x] done", None),
        ("- sign ‸```\n  # Tower", None),
        ("## What happened\n\n- [[Bridge]]‸\n\n## Open threads\n", Some("## What happened\n\n- [[Bridge]]\n- ‸\n\n## Open threads\n")),
        ("- Light‸\n  ---", None),
        ("- [ ] reed‸", Some("- [ ] reed\n- [ ] ‸")),
        ("- one‸ two", Some("- one\n- ‸ two")),
        ("- a\n\n- b‸", Some("- a\n\n- b\n- ‸")),
        ("- a\n\n- ‸", Some("- a\n\n‸")),
    ];
    let faults: Vec<String> = table
        .iter()
        .filter_map(|(before, after)| {
            let got = press(MarkdownKey::Enter, before);
            (got.as_deref() != *after)
                .then(|| format!("Enter on {before:?}: {got:?}, not {after:?}"))
        })
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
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
        // A pair at an autolink’s end would change its target: only the link tells.
        (Emphasis, "<https://x.org‸>", None),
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
        // A lone star is words or an empty item, three stars a rule: a pair there would turn one
        // into the other, which the Reader shows, so the key does nothing.
        (Emphasis, "Ünï \n*‸**", None),
        (Emphasis, "‸*", None),
        (Emphasis, "Ünï \n‸*", None),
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
        // An empty pair alone on its line is a rule to the parse; its key still takes it. A pair
        // that would make an item a rule (`* ****`), or a rule longer, does nothing.
        (Strong, "**‸**", Some("‸")),
        (Emphasis, "*‸**", None),
        (Emphasis, "**‸**", None),
        (Strong, "* ‸", None),
        (Emphasis, "*** ‸", None),
        // The reviews' probes (PR 993, two rounds): links keep their destinations, a setext
        // heading stays one, code and tables stay as they are.
        (Strong, "[the «ford»](ferry.md)", Some("[the **«ford»**](ferry.md)")),
        (Strong, "[the «ford](ferry».md)", None),
        (Strong, "«[the ford](ferry.md)»", Some("**«[the ford](ferry.md)»**")),
        (Strong, "[[«Ford»|Stone Bridge]]", None),
        (Strong, "[[Ford|«Stone Bridge»]]", Some("[[Ford|**«Stone Bridge»**]]")),
        (Strong, "- «Map\n\n  Second paragraph»", None),
        (Emphasis, "> first\n> «second»", Some("> first\n> *«second»*")),
        (Strong, "«Gate\n---»", None),
        (Strong, "«Gate\n===»", None),
        (Strong, "# «Gate»", Some("# **«Gate»**")),
        (Emphasis, "| «Gate» | A |\n|---|---|", None),
        (Strong, "- «Guard»\n  - Map", Some("- **«Guard»**\n  - Map")),
        (Strong, "- «Guard\n  - Map»", None),
        (Strong, "- Pond\n  «red fox»", Some("- Pond\n  **«red fox»**")),
        (Strong, "| [[Fireball|Blast]] | Cost |\n| «---» | --- |\n| Ace | two |", Some("| [[Fireball|Blast]] | Cost |\n| **«---»** | --- |\n| Ace | two |")),
        (Strong, "[[«Fireball»]]", None),
        (Strong, "«[[Fireball]]»", Some("**«[[Fireball]]»**")),
        (Strong, "[[Fireball|«Blast»]]", Some("[[Fireball|**«Blast»**]]")),
        (Strong, "![[«map».png]]", None),
        (Strong, "«Reed».", Some("**«Reed»**.")),
        (Emphasis, "«Reed».", Some("*«Reed»*.")),
        (Strong, "‘«reed»’", Some("‘**«reed»**’")),
        (Strong, "«é »at noon", Some("**«é** »at noon")),
        (Strong, "* «fern»", Some("* **«fern»**")),
        (Strong, "## «Ash»", Some("## **«Ash»**")),
        (Emphasis, "> «oak».", Some("> *«oak»*.")),
        (Strong, "(«ash»),", Some("(**«ash»**),")),
        (Strong, "«moss»'s root", Some("**«moss»**'s root")),
        (Emphasis, "«moss»'s root", Some("*«moss»*'s root")),
        (Emphasis, "## «夏»", Some("## *«夏»*")),
        (Strong, "- «é», reed", Some("- **«é»**, reed")),
        (Emphasis, "a «reed, »ash", Some("a *«reed,* »ash")),
        (Strong, "Dusk\n\n```\n- «reed»\n```", None),
        (Emphasis, "<div>\n- «reed»\n</div>", None),
        (Emphasis, "| «a» | b |\n|---|---|", None),
        (Emphasis, "A <!-- «reed» --> oak", None),
        (Strong, "- r«eed\n- o»ak", None),
        (Strong, "a `«co»de` b", None),
        (Strong, "a «`code` b»", Some("a **«`code` b»**")),
        (Strong, "<https://«x».org>", None),
        (Strong, "See [«map»].\n\n[map]: camp", None),
        (Strong, "‸", Some("**‸**")),
        (Emphasis, "‸", Some("*‸*")),
        (Strong, "a ‸b", Some("a **‸**b")),
    ];
    let faults: Vec<String> = table
        .iter()
        .filter_map(|(key, before, after)| {
            let got = press(*key, before);
            (got.as_deref() != *after)
                .then(|| format!("{key:?} on {before:?}: {got:?}, not {after:?}"))
        })
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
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
    prop::collection::vec(0..TOKENS.len(), 0..18)
        .prop_map(|picks| picks.into_iter().map(|pick| TOKENS[pick]).collect())
}

/// Layouts the reviews of PR 993 built: a lead, a marker, words and what follows them.
fn layouts() -> impl Strategy<Value = String> {
    let leads = [
        "",
        "A map.\n",
        "- First\n\n",
        "> ",
        "- First\n\t",
        "- First\n  > ",
    ];
    let markers = ["- ", "* ", "5. ", "9) ", "- [x] ", "> ", ">", ""];
    let words = [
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
    let follows = [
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
    ];
    (
        prop::sample::select(leads.to_vec()),
        prop::sample::select(markers.to_vec()),
        prop::sample::select(words.to_vec()),
        prop::sample::select(follows.to_vec()),
    )
        .prop_map(|(lead, marker, words, follow)| format!("{lead}{marker}{words}{follow}"))
}

/// A selection end from a number: any character boundary, or (`aimed`) one at a byte where
/// markup is (a link's brackets and target, a table's bars, a setext underline, a code span).
fn spot(source: &str, pick: usize, aimed: bool) -> usize {
    let marks: Vec<usize> = source
        .char_indices()
        .filter(|(_, c)| "[]()|-=`*!>\n".contains(*c))
        .map(|(at, _)| at)
        .collect();
    if aimed && !marks.is_empty() {
        marks[pick % marks.len()]
    } else {
        boundary(source, pick)
    }
}

/// The Reader's HTML of `words`, from the parse with the outline's options.
fn html(words: &str) -> String {
    let mut out = String::new();
    pulldown_cmark::html::push_html(
        &mut out,
        pulldown_cmark::Parser::new_ext(words, OUTLINE_OPTIONS),
    );
    out
}

/// `html` with `tags` taken out, and blanks. A paragraph right in a list item is taken out
/// too: a tight and a loose list differ by it, and the Reader shows their words the same way
/// (the one difference the outline does not hold either).
fn without(html: &str, tags: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut open: Vec<(String, bool)> = Vec::new();
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let end = rest[at..].find('>').map_or(rest.len(), |end| at + end + 1);
        let tag = &rest[at..end];
        let closing = tag.starts_with("</");
        let name = tag.trim_start_matches(['<', '/']);
        let name = &name[..name.find([' ', '>', '/']).unwrap_or(name.len())];
        // Only the tags the parse's HTML opens and closes nest; a comment or the words' own
        // HTML stands alone.
        let nests = matches!(
            name,
            "p" | "li"
                | "ul"
                | "ol"
                | "blockquote"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "pre"
                | "code"
                | "em"
                | "strong"
                | "del"
                | "a"
                | "table"
                | "thead"
                | "tbody"
                | "tr"
                | "th"
                | "td"
        );
        let lone = tag.ends_with("/>") || !nests;
        let in_item = open.last().is_some_and(|(open, _)| open == "li");
        let dropped = if closing {
            open.pop().is_some_and(|(_, dropped)| dropped)
        } else {
            let dropped = name == "p" && in_item;
            if !lone {
                open.push((name.to_owned(), dropped));
            }
            dropped
        };
        if !tags.contains(&name) && !dropped {
            out.push_str(tag);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out.retain(|c| !c.is_whitespace());
    out
}

/// The text outside the tags of `html`, without its stars.
fn without_stars(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            '*' if !inside => continue,
            _ => {}
        }
        out.push(c);
    }
    out
}

/// The oracle of a mark key, from the Reader's HTML and apart from the rule's own reading: with
/// the key's tags, `<hr />`, empty paragraphs and the stars of the words taken out, the HTML
/// before and after is the same, and the key's tag is there once more (marks put in), once less
/// (taken away), or as often (a pair: the marks are no element).
fn marks_agree(
    key: MarkdownKey,
    before: &str,
    selection: &Range<usize>,
    after: &str,
) -> Result<(), String> {
    let tag = if key == MarkdownKey::Strong {
        "strong"
    } else {
        "em"
    };
    let tags: &[&str] = &[tag, "hr"];
    let rest = |words: &str| without(&without_stars(&html(words)), tags).replace("<p></p>", "");
    if rest(before) != rest(after) {
        return Err(format!(
            "{key:?} on {before:?} changed more than its marks: {:?} became {:?}",
            html(before),
            html(after)
        ));
    }
    let count = |words: &str| html(words).matches(&format!("<{tag}>")).count();
    let (was, now) = (count(before), count(after));
    let expected = if selection.is_empty() {
        was
    } else if after.len() > before.len() {
        was + 1
    } else {
        was.wrapping_sub(1)
    };
    if now != expected {
        return Err(format!(
            "{key:?} on {before:?}: {now} <{tag}> after, {was} before: {:?}",
            html(after)
        ));
    }
    Ok(())
}

/// The oracle of Enter, from the Reader's HTML: with the lists' and quotes' tags, paragraphs and
/// task boxes taken out, the HTML before and after is the same (no paragraph became code, a
/// heading or a table, no link changed); `reader_agrees` checks the items.
fn enter_agrees(before: &str, after: &str) -> Result<(), String> {
    let structure = ["ul", "ol", "li", "p", "blockquote", "input"];
    if without(&html(before), &structure) != without(&html(after), &structure) {
        return Err(format!(
            "Enter on {before:?} changed more than its lists: {:?} became {:?}",
            html(before),
            html(after)
        ));
    }
    Ok(())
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

    /// B3 and the one claim: Ctrl+B or Ctrl+I gives `None`, or its result changes the Reader's
    /// HTML by its marks alone (`marks_agree`); twice gives back the exact words, and the exact
    /// selection when the first press put the marks in.
    #[test]
    fn a_mark_key_twice_gives_back_the_words(
        source in prop_oneof![note(), starry(), listy(), layouts()],
        picks in (any::<usize>(), any::<usize>()),
        aimed in any::<bool>(),
        reversed in any::<bool>(),
        strong in any::<bool>(),
    ) {
        let key = if strong { MarkdownKey::Strong } else { MarkdownKey::Emphasis };
        let (a, b) = (spot(&source, picks.0, aimed), spot(&source, picks.1, aimed));
        let selection = a.min(b)..a.max(b);
        if let Some((once, edit)) = apply(key, &source, selection.clone(), reversed) {
            if let Err(fault) = marks_agree(key, &source, &selection, &once) {
                prop_assert!(false, "{}", fault);
            }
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

    /// A and the one claim: for every caret, Enter is the native line break (`None`), or it
    /// changes only the caret's line, the Reader's HTML by its lists alone (`enter_agrees`), and
    /// its items by one item in the same list at the same depth (an empty item: one fewer, or one
    /// level out; `reader_agrees`); the caret is after the new line's marks, or at the end of the
    /// emptied line.
    #[test]
    fn enter_changes_only_the_carets_line(
        source in prop_oneof![note(), listy(), layouts()],
        pick in any::<usize>(),
        aimed in any::<bool>(),
    ) {
        let at = spot(&source, pick, aimed);
        if let Some((after, edit)) = apply(MarkdownKey::Enter, &source, at..at, false) {
            let caret = edit.after().expect("a replace states its selection").range();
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
            let mark_end = range.start + text.len();
            prop_assert_eq!(caret, mark_end..mark_end, "the caret is after the marks Enter wrote");
            if let Err(fault) = enter_agrees(&source, &after) {
                prop_assert!(false, "{}", fault);
            }
            if let Err(fault) = reader_agrees(&source, at..at, range, &text, &after) {
                prop_assert!(false, "{}", fault);
            }
        }
    }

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

    /// The wikilink option of the outline's parse reads `[[links]]` and changes no block: the
    /// blocks are the Reader's options' blocks (but in a table, issue 994).
    #[test]
    fn the_wikilink_option_changes_no_block(source in prop_oneof![note(), starry(), listy(), layouts()]) {
        use pulldown_cmark::{Event, Parser};
        let blocks = |options| {
            Parser::new_ext(&source, options)
                .into_offset_iter()
                .filter_map(|(event, range)| match event {
                    Event::Start(tag) if !matches!(
                        tag.to_end(),
                        TagEnd::Link | TagEnd::Image | TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough
                    ) => Some((Some(tag.to_end()), range)),
                    Event::Rule => Some((None, range)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        if !source.contains('|') {
            prop_assert_eq!(blocks(READER_OPTIONS), blocks(OUTLINE_OPTIONS));
        }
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
    use pulldown_cmark::{Event, Parser, Tag};
    let events: Vec<_> = Parser::new_ext(source, OUTLINE_OPTIONS)
        .into_offset_iter()
        .collect();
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
