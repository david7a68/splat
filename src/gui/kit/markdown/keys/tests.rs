//! The Markdown keys as the DM gets them: each rule's proposal (`markdown_keys`) and the
//! Reader's guard (`keys::accepts`), with an index that knows the campaign's names and art with a
//! local image. The oracle of the properties is the same Reader (`Shown`).
use super::*;
use proptest::prelude::*;
use splat_content_ui::note_editor::markdown_keys::{MarkdownKey, markdown_key, samples};
use splat_content_ui::note_editor::parse;

thread_local! {
    /// An index that knows the built-in names (`Fireball`), one for each test thread.
    static INDEX: &'static crate::lookup::ContentIndex =
        Box::leak(Box::new(crate::lookup::ContentIndex::load(&[], None).expect("the index")));
}

/// The one image with a local copy.
fn art(url: &str) -> Option<PathBuf> {
    (url == "https://a/map.png").then(|| PathBuf::from("map.png"))
}

/// The key's proposal on `words`, where the Reader agrees with it. The Reader prepares the
/// blocks that hold the edit or the whole note (`Tier`): both give one answer.
fn guarded(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<Proposal> {
    let proposal = markdown_key(key, words, selection, reversed)?;
    let answer = |tier| {
        INDEX.with(|index| accepts_by(words, &proposal, Some(index), None, &art, None, tier))
    };
    let units = answer(Tier::Units);
    assert_eq!(
        units,
        answer(Tier::Whole),
        "both tiers give one answer: {key:?} on {words:?}, {:?}",
        proposal.declared
    );
    units.then_some(proposal)
}

fn line_start(words: &str, at: usize) -> usize {
    words[..at].rfind('\n').map_or(0, |n| n + 1)
}

fn line_end(words: &str, at: usize) -> usize {
    words[at..].find('\n').map_or(words.len(), |n| at + n)
}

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

/// The words and selection after `key`, shown; `None` when the key does nothing (its rule does
/// not apply, or the Reader does not agree).
fn press(key: MarkdownKey, before: &str) -> Option<String> {
    let (words, selection) = marked(before);
    let (after, proposal) = apply(key, &words, selection.clone(), false)?;
    assert_eq!(
        proposal.edit.before.range(),
        selection,
        "the edit states the selection before it"
    );
    if key == MarkdownKey::Enter
        && let Err(fault) = reader_agrees(&words, &proposal, &after)
    {
        return Some(format!("the Reader disagrees: {fault}"));
    }
    Some(shown(&after, proposal.edit.after.range()))
}

/// The Reader's list items (the line its marker is on, how deep in lists it is), and the
/// kinds of the blocks that start before each byte, read from the parse here apart from the
/// rule's own reading.
struct Drawn {
    caret_depth: usize,
    items: Vec<(usize, usize)>,
    blocks: Vec<(usize, pulldown_cmark::TagEnd)>,
}

fn drawn(words: &str, caret: usize) -> Drawn {
    let mut caret_depth = 0;
    use pulldown_cmark::{Event, TagEnd};
    let line_of = |at: usize| words[..at].matches('\n').count();
    let mut items = Vec::new();
    let mut blocks = Vec::new();
    let mut open: Vec<TagEnd> = Vec::new();
    for (event, range) in parse(words) {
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
                    if marker < caret && caret <= range.end {
                        caret_depth = lists;
                    }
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
    Drawn {
        caret_depth,
        items,
        blocks,
    }
}

/// Whether the Reader agrees with Enter's edit (`range` became `text`, the caret was at
/// `selection`): the caret's line went on as one more item in the same list at the same depth
/// (a quote line: the same items), or its empty item went (one item fewer, or one level out);
/// and no block that starts before the caret's line changed kind.
fn reader_agrees(before: &str, proposal: &Proposal, after: &str) -> Result<(), String> {
    let Replacement { range, text, .. } = &proposal.edit;
    let selection = proposal.edit.before.range();
    let old = drawn(before, selection.start);
    let new = drawn(after, proposal.edit.after.range().start);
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
        // A separating blank moves the current item as well as those below it.
        let (gap, new_line) = if let Some((prefix, next)) = new_line.split_once('\n') {
            if range.start != start || prefix != &before[start..selection.start] {
                return Err(format!(
                    "the separator must preserve the item's prefix: {text:?}"
                ));
            }
            (1, next)
        } else {
            (0, new_line)
        };
        expected = old
            .items
            .iter()
            .map(|&(at, depth)| {
                (
                    at + usize::from(at > line) + gap * usize::from(at >= line),
                    depth,
                )
            })
            .collect();
        if new_line.contains(|c: char| !matches!(c, ' ' | '\t' | '>')) {
            let depth = old.caret_depth;
            if depth == 0 {
                return Err(format!(
                    "a list marker on a line after no item: {before:?} → {after:?}"
                ));
            }
            expected.push((line + 1 + gap, depth));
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
        if *range != (start..line_end(before, selection.start)) {
            return Err(format!(
                "an empty line's Enter rewrites the line: {range:?}"
            ));
        }
        let mut got = new.items.clone();
        got.sort_unstable();
        if matches!(proposal.declared, Declared::QuoteEnds) {
            if new.items != old.items {
                return Err(format!(
                    "ending the quote changed its item: {before:?} → {after:?}"
                ));
            }
            return Ok(());
        }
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
        // A blank quoted line splits only the paragraph at the caret.
        ("> a‸\n> b", Some("> a\n> ‸\n> b")),
        ("> a  ‸\n> b", Some("> a  \n> ‸\n> b")),
        ("> a\n> **b**‸\n> [c](camp.md)", Some("> a\n> **b**\n> ‸\n> [c](camp.md)")),
        ("> > a‸\n> > b", Some("> > a\n> > ‸\n> > b")),
        ("> a‸\nb", None),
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
        // Separate the list from the paragraph so the empty marker stays an item.
        ("Pond\n- ‸fish", Some("Pond\n\n- \n- ‸fish")),
        ("Pond\n1. ‸fish", Some("Pond\n\n1. \n2. ‸fish")),
        ("Pond\n\n- ‸fish", Some("Pond\n\n- \n- ‸fish")),
        ("Pond\n- f‸ish", Some("Pond\n- f\n- ‸ish")),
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
        // The reviews' probes (PR 993, two rounds): each concrete input not already above, with
        // what the key does.
        ("99) 塔‸\n", Some("99) 塔\n100) ‸\n")),
        ("99) «塔»\n", Some("‸\n")),
        ("- ash\n  + birch\n    * ‸", None),
        ("- ash\n\t+ birch\n\t\t* ‸", None),
        ("‸- reed", None),
        ("-word‸", None),
        ("1.word‸", None),
        ("--‸", None),
        ("* * *‸", None),
        ("Reed\n  2. stem‸", None),
        ("- [« ] r»eed", None),
        ("- r«eed\n- o»ak", None),
        ("- reed‸\n---", Some("- reed\n- ‸\n---")),
        ("- [x] fish‸", Some("- [x] fish\n- [ ] ‸")),
        ("- item\n  - ‸", None),
        ("9. Watch‸\n\n       ferry toll", None),
        ("- Gate‸\n  ---", None),
        ("- Gate‸\n  ===", None),
        ("- Marked‸\n  [ford]: road.md\n\n[ford]", None),
        ("- Gate ‸# Tower", None),
        ("- > ‸\n- next", Some("- ‸\n- next")),
        ("- > ‸", Some("- ‸")),
        ("1. > ‸", Some("1. ‸")),
        ("- Write ‸```rust\n- Stone", None),
        ("> guard‸\n---", Some("> guard\n> ‸\n---")),
        ("- First\n\n  second‸\n\n- End", Some("- First\n\n  second\n- ‸\n\n- End")),
        ("- First\n\n  second‸", Some("- First\n\n  second\n- ‸")),
        ("1. First\n\n   sec‸ond\n2. End", Some("1. First\n\n   sec\n2. ‸ond\n2. End")),
        ("- [x] First\n\n  second‸", Some("- [x] First\n\n  second\n- [ ] ‸")),
        ("- First\n  - Inner\n\n    second‸", Some("- First\n  - Inner\n\n    second\n  - ‸")),
        ("- 1. child\n\n  parent‸", Some("- 1. child\n\n  parent\n- ‸")),
        ("- First\n\n  ‸second", None),
        // The hard break's blanks stay at the line's end, where they draw nothing.
        ("- First  ‸\n  second", Some("- First  \n- ‸\n  second")),
        ("- ‸# Gate", None),
        // A block in the item after the caret's line goes on in the new item: the Reader draws
        // it the same, after one more item, which is what Enter declares.
        ("- Camp‸\n  | Bridge | Ford |\n  |---|---|", Some("- Camp\n- ‸\n  | Bridge | Ford |\n  |---|---|")),
        ("- Ford‸\n  # Gate", Some("- Ford\n- ‸\n  # Gate")),
        ("- Ford‸\n  > Open", Some("- Ford\n- ‸\n  > Open")),
        ("- Ford‸\n  ```\n  hi\n  ```", Some("- Ford\n- ‸\n  ```\n  hi\n  ```")),
        ("- \t\tBridge‸", None),
        ("- item\n  > [!note]‸", Some("- item\n  > [!note]\n  > ‸")),
        ("9) «drag»on\n10) next", Some("9) \n10) ‸on\n10) next")),
        // The next line goes on in the new item; the Reader draws its `[x]` as words there too.
        ("- Map‸\n  [x] Done", Some("- Map\n- ‸\n  [x] Done")),
        ("- Map‸\n  [ ] Next", Some("- Map\n- ‸\n  [ ] Next")),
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

/// C: Tab (`Nest`) and Shift+Tab (`Unnest`) in a list item. `None`: the key does nothing.
#[test]
fn tab_nests_a_list_item_and_shift_tab_moves_it_out() {
    use MarkdownKey::{Nest, Unnest};
    #[rustfmt::skip]
    let table: &[(MarkdownKey, &str, Option<&str>)] = &[
        // In: under the item above, blanks to its words.
        (Nest, "- ash\n- bi‸rch", Some("- ash\n  - bi‸rch")),
        (Nest, "- ash\n- ‸birch", Some("- ash\n  - ‸birch")),
        (Nest, "- ash\n‸- birch", Some("- ash\n  ‸- birch")),
        (Nest, "- [ ] ash\n- [x] birch‸", Some("- [ ] ash\n  - [x] birch‸")),
        (Nest, "- ash\n- birch‸\n- fir", Some("- ash\n  - birch‸\n- fir")),
        // What is in the item moves with it.
        (Nest, "- ash\n- birch‸\n\t- fir\n\n\t  more fir", Some("- ash\n\t- birch‸\n\t\t- fir\n\n\t\t  more fir")),
        // It joins the items already nested in the item above, at their indent.
        (Nest, "- ash\n  - oak\n- birch‸", Some("- ash\n  - oak\n  - birch‸")),
        (Nest, "- ash\n\t- oak\n- birch‸", Some("- ash\n\t- oak\n\t- birch‸")),
        // A tab where a line of the item is indented with one.
        (Nest, "- [ ] Vault\n- [ ] Gate‸\n\tFind the key", Some("- [ ] Vault\n\t- [ ] Gate‸\n\t\tFind the key")),
        // A tab where the note nests its lists with tabs.
        (Nest, "- a\n\t- b\n\nWords\n\n- ash\n- birch‸", Some("- a\n\t- b\n\nWords\n\n- ash\n\t- birch‸")),
        // A note that indents with blanks gets blanks, to the words of the item above.
        (Nest, "- ash\n  - oak\n- birch\n- fir‸", Some("- ash\n  - oak\n- birch\n  - fir‸")),
        (Nest, "1. ash\n   - oak\n2. birch\n3. fir‸", Some("1. ash\n   - oak\n2. birch\n   1. fir‸")),
        // A tab too short for the words above: blanks.
        (Nest, "100. ash\n101. birch‸", Some("100. ash\n     1. birch‸")),
        // A numbered item starts its list at 1, or counts on in the list it joins; the items
        // below it count again.
        (Nest, "1. ash\n2. birch‸", Some("1. ash\n   1. birch‸")),
        (Nest, "1. ash\n2. birch‸\n3. fir", Some("1. ash\n   1. birch‸\n3. fir")),
        (Nest, "1. ash\n\t1. oak\n2. birch‸", Some("1. ash\n\t1. oak\n\t2. birch‸")),
        (Nest, "1. ash\n2. ‸12birch", Some("1. ash\n   1. ‸12birch")),
        // A number with more or fewer digits keeps the item's other lines under its words.
        (Nest, "10. ash\n11. birch‸\n    - oak", Some("10. ash\n    1. birch‸\n       - oak")),
        // The indent follows the list's own nesting, not another list's.
        (Nest, "- Old\n- New‸\n\t- [ ] Key\n\nSomething else\n\n- Root\n  - Leaf", Some("- Old\n\t- New‸\n\t\t- [ ] Key\n\nSomething else\n\n- Root\n  - Leaf")),
        (Nest, "- Root\n  - Leaf\n\nSomething else\n\n- Old\n- New‸\n\t- [ ] Key", Some("- Root\n  - Leaf\n\nSomething else\n\n- Old\n\t- New‸\n\t\t- [ ] Key")),
        // Blanks before a top-level marker are no nesting.
        (Nest, "  - Scout\n- Vault\n- Gate‸\n\t- Key", Some("  - Scout\n- Vault\n\t- Gate‸\n\t\t- Key")),
        // A tab that stops short of the words above: blanks.
        (Nest, "- Camp\n\t- Tent\n- Rooms\n  1. Vault\n  2. Gate‸", Some("- Camp\n\t- Tent\n- Rooms\n  1. Vault\n     1. Gate‸")),
        // Where it cannot join the list (another delimiter, words between), it starts at 1.
        (Nest, "1. ash\n   1) oak\n   2) elm\n2. birch‸", Some("1. ash\n   1) oak\n   2) elm\n   1. birch‸")),
        (Nest, "1. ash\n   1. oak\n   2. elm\n\n   Old roots.\n2. birch‸", Some("1. ash\n   1. oak\n   2. elm\n\n   Old roots.\n   1. birch‸")),
        // A selection that ends at the start of a line holds nothing of that line's item.
        (Nest, "- ash\n- «birch\n»- fir", Some("- ash\n  - «birch\n»- fir")),
        // Numbers count as the Reader draws them, also in a list written `1.` throughout.
        (Nest, "1. ash\n   1. gem\n   1. map\n1. ke‸y", Some("1. ash\n   1. gem\n   1. map\n   3. ke‸y")),
        // A new indent inside a comment, HTML or code would change their words.
        (Nest, "- one\n- two‸\n  <!-- a\n  b -->", None),
        (Nest, "- Vault\n- Trap‸ <!-- Reminder\n  open gate -->", None),
        (Nest, "- Vault\n- Trap‸ %% Reminder\n  open gate %%", None),
        (Nest, "- Vault\n- Trap‸ <span\n  title=gate>x</span>", None),
        (Nest, "- Vault\n- Trap‸\n\n  <div>\n  gate\n  </div>", None),
        (Unnest, "- Vault\n\t- Trap‸\n\t  ```\n  \t\tfire()\n\t  ```", None),
        (Nest, "- Vault\n- Trap‸\n\n      fire()", None),
        // A comment on one line moves with its item.
        (Nest, "- Vault\n- Trap‸ <!-- Reminder -->", Some("- Vault\n  - Trap‸ <!-- Reminder -->")),
        // A line of the items indented another way would leave its place.
        (Nest, "- Vault\n  - [x] Witness-A\n  - Trap‸\n\t- [x] Witness-B\n- [ ] Witness-C", None),
        (Unnest, "- Vault\n  - Trap‸\nlazy words", None),
        // A selection over several items moves them all.
        (Nest, "- ash\n- b«irch\n- f»ir", Some("- ash\n  - b«irch\n  - f»ir")),
        (Nest, "- ash\n- b«irch\n\t- oak\n- f»ir", Some("- ash\n\t- b«irch\n\t\t- oak\n\t- f»ir")),
        // The first item has no item above it.
        (Nest, "- ash‸", None),
        (Nest, "- ash\n- birch\n\t- oak‸", None),
        // Not a list item, in a quote, or on another item's line.
        (Nest, "ash‸", None),
        (Nest, "‸", None),
        (Nest, "> - ash\n> - birch‸", None),
        (Nest, "- ash\n- - birch‸", None),
        (Nest, "```\n- ash\n- birch‸\n```", None),
        // Out: to the indent of the parent item, after it.
        (Unnest, "- ash\n\t- bi‸rch", Some("- ash\n- bi‸rch")),
        (Unnest, "- ash\n  - birch‸", Some("- ash\n- birch‸")),
        (Unnest, "- ash\n\t- birch‸\n\t\t- fir", Some("- ash\n- birch‸\n\t- fir")),
        (Unnest, "- ash\n\t- oak\n\t- birch‸\n- fir", Some("- ash\n\t- oak\n- birch‸\n- fir")),
        // Another delimiter starts a list of its own, at 1.
        (Unnest, "1. Vault\n2. Gate\n   1) Key‸", Some("1. Vault\n2. Gate\n1) Key‸")),
        (Unnest, "9. Vault\n   1. Gate‸\n      - Key", Some("9. Vault\n10. Gate‸\n    - Key")),
        // A tab still reaches the words after the number grows or shrinks.
        (Unnest, "9. Vault\n\t1. Gate‸\n\t\t- Key", Some("9. Vault\n10. Gate‸\n\t- Key")),
        (Unnest, "1. Vault\n\n    9. Gate‸\n        - Trap\n    10. Key\n\t\t- [ ] Check lock", Some("1. Vault\n\n2. Gate‸\n    - Trap\n    1. Key\n\t\t- [ ] Check lock")),
        // The items after it, now its own, start their numbered list at 1.
        (Unnest, "9. Vault\n   1. Gate‸\n   2. Key", Some("9. Vault\n10. Gate‸\n    1. Key")),
        (Unnest, "1. Vault\n   1. Gate‸\n   2. Key\n   3. Lock", Some("1. Vault\n2. Gate‸\n   1. Key\n   3. Lock")),
        // They join the list it already holds as they are.
        (Unnest, "1. Vault\n   1. Gate‸\n      1. Trap\n   2. Key", Some("1. Vault\n2. Gate‸\n   1. Trap\n   2. Key")),
        (Unnest, "9. Vault\n   1. Gate‸\n      - Trap\n   2. Key\n      See the map", Some("9. Vault\n10. Gate‸\n    - Trap\n    1. Key\n       See the map")),
        // A restarted number with fewer digits keeps its item's words in place, and a comment
        // in the lines the move changes stops it.
        (Unnest, "1. Vault\n\n    9. Gate‸\n\n    10. Key\n        more", Some("1. Vault\n\n2. Gate‸\n\n    1. Key\n       more")),
        (Unnest, "9. Vault\n   1. Gate‸\n   2. Key %% Secret\n      answer %%", None),
        // With no change to the indent, the number alone can change before the comment.
        (Unnest, "1. Vault\n   1. Gate‸\n   2. Key %% Secret\n      answer %%", Some("1. Vault\n2. Gate‸\n   1. Key %% Secret\n      answer %%")),
        // A selection's end at a line start stays before that line's new indent.
        (Unnest, "9. Vault\n   1. «Gate\n»   2. Key", Some("9. Vault\n10. «Gate\n»    1. Key")),
        // The items after it in its list are then its own.
        (Unnest, "- ash\n\t- birch‸\n\t- fir", Some("- ash\n- birch‸\n\t- fir")),
        (Unnest, "1. ash\n\t1. birch‸\n2. fir", Some("1. ash\n2. birch‸\n2. fir")),
        (Unnest, "- [ ] ash\n\t- [ ] birch‸", Some("- [ ] ash\n- [ ] birch‸")),
        (Unnest, "- ash\n\t- «birch\n\t- f»ir", Some("- ash\n- «birch\n- f»ir")),
        (Unnest, "1. ash\n1. birch\n   1. ke‸y\n1. lock", Some("1. ash\n1. birch\n3. ke‸y\n1. lock")),
        // What the parent holds after the list would become the moved item's.
        (Unnest, "- Vault\n  - Tr‸ap\n\n  Only the vault has the seal.", None),
        // A top-level item has no level out.
        (Unnest, "- ash‸", None),
        (Unnest, "- ash\n- birch‸", None),
        (Unnest, "> - ash\n>   - birch‸", None),
        (Unnest, "birch‸", None),
        // Tab and Shift+Tab give back the item.
        (Unnest, "- ash\n\t- bi‸rch\n- fir", Some("- ash\n- bi‸rch\n- fir")),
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
    // An item with a code block does not move, whatever its indents: a new indent could change
    // the code's words.
    let code = |words: &str| {
        use pulldown_cmark::{Event, Tag, TagEnd};
        let (mut open, mut text) = (false, String::new());
        for (event, _) in parse(words) {
            match event {
                Event::Start(Tag::CodeBlock(_)) => open = true,
                Event::End(TagEnd::CodeBlock) => open = false,
                Event::Text(words) if open => text.push_str(&words),
                _ => {}
            }
        }
        text
    };
    for base in ["- Vault\n  - Key\n", "- Vault\n", "1. Vault\n   1. Key\n"] {
        for marker in ["- ", "1. "] {
            for fence in ["  ", "   ", "    ", "\t", "  \t", "\t  "] {
                for indent in [
                    "  ", "    ", "\t", "\t ", "   \t", " \t", "\t  ", "  \t ", "      ",
                ] {
                    let words = format!(
                        "{base}{marker}Trap\n{fence}```\n{fence}when ready:\n{indent}fire()\n{fence}```"
                    );
                    let at = words.find("Trap").unwrap() + 1;
                    for key in [Nest, Unnest] {
                        if let Some(proposal) = markdown_key(key, &words, at..at, false) {
                            let mut after = words.clone();
                            after.replace_range(proposal.edit.range.clone(), &proposal.edit.text);
                            assert_eq!(
                                code(&after),
                                code(&words),
                                "{key:?}: {words:?} became {after:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    // The rule itself refuses what the Reader would refuse there: a line of the items without
    // the first item's indent.
    for (key, before) in [
        (
            Nest,
            "- Vault\n  - [x] Witness-A\n  - Trap‸\n\t- [x] Witness-B\n- [ ] Witness-C",
        ),
        (Unnest, "- Vault\n  - Trap‸\nlazy words"),
    ] {
        let (words, selection) = marked(before);
        assert!(
            markdown_key(key, &words, selection, false).is_none(),
            "{key:?} on {before:?}"
        );
    }
    // The Reader holds every moved item to its declared depth, also one the edit's bytes end
    // before: an edit that moves only the first line of the items is refused.
    {
        let words = "- Vault\n- Trap\n\t- Witness\n- Gate";
        let mut proposal = markdown_key(Nest, words, 10..10, false).expect("Trap nests");
        let trap = words.find("- Trap").unwrap();
        proposal.edit.range = trap..trap;
        proposal.edit.text = "\t".into();
        let answer = INDEX
            .with(|index| accepts_by(words, &proposal, Some(index), None, &art, None, Tier::Whole));
        assert!(!answer, "{:?}", proposal.declared);
    }
    // The edit holds only the bytes it changes: a selection in an item below stays on its
    // words in another view of the note.
    {
        use splat_content_ui::note_editor::history::{Versions, path};
        let mut words = "- a\n- b\n- c is closed\n- d".to_owned();
        let mut versions = Versions::new();
        let revision = versions.snapshot(&words).revision;
        let closed = words.find("closed").unwrap();
        let proposal = guarded(Nest, &words, 6..6, false).expect("b nests");
        versions.edit(&mut words, revision, proposal.edit.into_edit(false));
        let snapshot = versions.snapshot(&words);
        let path = path(&snapshot, revision, None).expect("a path");
        let kept = path.iter().fold(closed..closed + 6, |held, (change, _)| {
            change.covering(held)
        });
        assert_eq!(&words[kept], "closed", "in {words:?}");
    }
    // Where the caret is in a list item, Tab is the list's, also where the item cannot move.
    use splat_content_ui::note_editor::markdown_keys::in_list_item;
    for (words, at, inside) in [
        ("- ash", 3, true),
        ("- ash\n\t- birch", 10, true),
        ("1. ash\n\n   more ash", 14, true),
        ("ash", 1, false),
        ("- ash\n\nbirch", 9, false),
        ("", 0, false),
    ] {
        assert_eq!(in_list_item(words, at..at), inside, "{words:?} at {at}");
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
        // Ctrl+I can restore the outer marks even when there is emphasis inside.
        (Emphasis, "«-*x*b»", Some("*«-*x*b»*")),
        (Emphasis, "«one _two_ three»", Some("*«one _two_ three»*")),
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
        // Issue 1217: a `%%` comment over many blocks beside the edit: the Reader reads it whole.
        (Strong, "%% a\n\nb %%\n\n- Vault\n- «Trap»", Some("%% a\n\nb %%\n\n- Vault\n- **«Trap»**")),
        (Strong, "Words %% a\n\n- x\n\nb %%\n\n- Vault\n- «Trap»", Some("Words %% a\n\n- x\n\nb %%\n\n- Vault\n- **«Trap»**")),
        (Emphasis, "%% a\n\nb %%\n\n- Vault\n- «Trap»", Some("%% a\n\nb %%\n\n- Vault\n- *«Trap»*")),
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
        // that would make words or an item a rule (`**` to `******`, `* ****`) does nothing; in
        // a rule, the Reader draws the same rule.
        (Strong, "**‸**", Some("‸")),
        (Emphasis, "*‸**", None),
        (Emphasis, "**‸**", Some("***‸***")),
        (Strong, "* ‸", None),
        (Emphasis, "*** ‸", Some("*** *‸*")),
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
        // Issue 994: a link's `|` in a table row is a cell's bar, so the lines are a paragraph
        // (as in Obsidian); with the `|` escaped they are a table. No key writes marks there.
        (Strong, "| [[Fireball|Blast]] | Cost |\n| «---» | --- |\n| Ace | two |", None),
        (Strong, "| [[Fireball|Blast]] | Cost |\n| --- | --- |\n| «Ace» | two |", None),
        (Strong, "| [[Fireball\\|Blast]] | Cost |\n| --- | --- |\n| «Ace» | two |", None),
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
        (Emphasis, "‸", Some("*‸*")),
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

    // Only an open cell gives the key permission to style these words.
    // The last link gets its destination from outside the table.
    let source = "| Post | Signal |\n| :--- | ---: |\n| café \\| [ford](gate.md) | [ferry] |\n\n[ferry]: ship.md";
    let mut note = splat_content_ui::note_editor::NoteModel::new(source);
    let table = note.table_at(0).unwrap();
    let start = source.find("café").unwrap();
    let check = |words: &str, proposal: &Proposal| accepts(words, proposal, None, None, &art, None);
    assert!(note.open_cell(table.cell(1, 0), start));
    note.set_selection(note.select(start..start + "café".len(), true));
    note.markdown_key(Strong, check)
        .expect("style the cell without changing its pipes or links");
    assert_eq!(note.source(), source.replace("café", "**café**"));
    assert_eq!(note.active_cell(), Some(table.cell(1, 0)));
    note.markdown_key(Strong, check).expect("toggle off");
    assert_eq!(note.source(), source);
    for (column, protected) in [(0, "gate.md"), (1, "ferry"), (0, "ford](gate.md) | [ferry")] {
        let at = source.find(protected).unwrap();
        assert!(note.open_cell(table.cell(1, column), at));
        note.set_selection(note.select(at..at + protected.len(), false));
        assert!(
            note.markdown_key(Emphasis, check).is_none(),
            "{protected:?}"
        );
        assert_eq!(note.source(), source);
    }
}

/// The key's guarded proposal on `words` and `selection`, applied: the words after, and the
/// proposal.
fn apply(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<(String, Proposal)> {
    let proposal = guarded(key, words, selection, reversed)?;
    let Replacement { range, text, .. } = &proposal.edit;
    let mut after = words.to_owned();
    after.replace_range(range.clone(), text);
    Some((after, proposal))
}

/// A note: leading blank lines, pieces with gaps between, and a last newline or none.
fn note() -> impl Strategy<Value = String> {
    (
        0..3usize,
        prop::collection::vec((0..samples::PIECES.len(), 0..samples::GAPS.len()), 0..12),
        any::<bool>(),
    )
        .prop_map(|(lead, parts, last_newline)| {
            let mut text = "\n".repeat(lead);
            for (piece, gap) in parts {
                text.push_str(samples::PIECES[piece]);
                text.push_str(samples::GAPS[gap]);
            }
            if !last_newline {
                while text.ends_with('\n') {
                    text.pop();
                }
            }
            text
        })
}

/// A note (`note`) with `%%` marks put in at a few places: comments that run over blocks, a
/// comment's end in the block beside the edit, and one left open (issue 1217).
fn commented() -> impl Strategy<Value = String> {
    (note(), prop::collection::vec(any::<usize>(), 1..4)).prop_map(|(mut text, picks)| {
        for pick in picks {
            text.insert_str(boundary(&text, pick), "%%");
        }
        text
    })
}

/// A character boundary of `text`, from a number.
fn boundary(text: &str, pick: usize) -> usize {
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

/// What the Reader shows of a note, as the oracle reads it, apart from the guard: every link's
/// words and target; every block with ink that is not words (a figure with its caption, a
/// table, a heading, a rule, a managed block), in order; the words' characters that are not
/// blank, in order; and each list item's level and number.
#[derive(Debug, PartialEq)]
struct Shown {
    links: Vec<(String, LinkTarget)>,
    blocks: Vec<String>,
    words: String,
    /// Each character of `words` with its look, and whether its source is in `free`.
    looks: Vec<(char, Look, bool)>,
    items: Vec<(usize, Option<u64>)>,
}

/// `free`: the bytes of words whose bold may link them to Lookup (the key's own words); such a
/// link is left out.
/// `free`: the bytes of words whose bold may link them to Lookup (the key's own words); such a
/// link is left out.
fn shown_of(words: &str, free: Option<&Range<usize>>) -> Shown {
    let prepared = INDEX.with(|index| {
        parse::prepare(
            words,
            &Inputs {
                index: Some(index),
                art: &art,
                ..Inputs::reader(Source::Written)
            },
        )
    });
    let mut shown = Shown {
        links: Vec::new(),
        blocks: Vec::new(),
        words: String::new(),
        looks: Vec::new(),
        items: Vec::new(),
    };
    for block in &prepared.blocks {
        match block {
            Block::Paragraph(paragraph) => {
                let text = &paragraph.words.text;
                let map = paragraph.words.source.as_ref();
                let source = |link: &crate::gui::kit::markdown::parse::Link| {
                    let map = map?;
                    Some(
                        map.at(ShownByte(link.range.start), false)?.0
                            ..map.at(ShownByte(link.range.end), true)?.0,
                    )
                };
                let own = |link: &crate::gui::kit::markdown::parse::Link| {
                    matches!(link.target, LinkTarget::Lookup(_))
                        && free.zip(source(link)).is_some_and(|(free, source)| {
                            free.start <= source.start && source.end <= free.end
                        })
                };
                shown.links.extend(
                    paragraph
                        .links
                        .iter()
                        .filter(|link| !own(link))
                        .map(|link| (text[link.range.clone()].to_owned(), link.target.clone())),
                );
                shown
                    .words
                    .extend(text.chars().filter(|c| !c.is_whitespace()));
                // Each character's look, read from the paragraph's own stretches.
                for (at, c) in text.char_indices().filter(|(_, c)| !c.is_whitespace()) {
                    let look = paragraph
                        .words
                        .looks
                        .iter()
                        .find(|(stretch, _)| stretch.start <= at && at < stretch.end)
                        .map(|(_, look)| *look)
                        .expect("every character has a look");
                    let held = map
                        .and_then(|map| map.at(ShownByte(at), false))
                        .zip(free)
                        .is_some_and(|(source, free)| free.contains(&source.0));
                    shown.looks.push((c, look, held));
                }
                if let Some(lead) = lead_of(paragraph) {
                    shown.items.push((paragraph.depth, lead.number));
                }
            }
            Block::Gap(_)
            | Block::Blank
            | Block::Hidden { .. }
            | Block::QuoteStart
            | Block::QuoteEnd => {}
            Block::Rule { .. } => shown.blocks.push("rule".into()),
            Block::Heading(words) => shown.blocks.push(format!("heading {words}")),
            Block::Anchor(id) => shown.blocks.push(format!("block ^{id}")),
            Block::Section { title, .. } => shown.blocks.push(format!("section {title}")),
            Block::Managed(name) => shown.blocks.push(format!("managed {name}")),
            Block::Figures(figures, caption) => shown.blocks.push(format!(
                "figures {:?} {caption}",
                figures
                    .iter()
                    .map(|figure| &figure.path)
                    .collect::<Vec<_>>()
            )),
            Block::Table(table) => shown.blocks.push(format!("table {:?}", table.rows)),
            Block::Fields(rows) => shown.blocks.push(format!("fields {rows:?}")),
            Block::Embed(embed) => shown.blocks.push(format!("embed {:?}", embed.shown)),
        }
    }
    shown
}

/// The oracle: what the Reader shows after the key is what it showed before, changed by what
/// the key declares alone. The links go to the same targets (a bold name the campaign knows,
/// the key's own words, may become or stop being a link to Lookup); the figures, captions,
/// tables, headings and rules are the same (a pair's stars may show as a rule); the words are
/// the same (a pair's stars aside); the list items are the same, but one more (a new item),
/// one less (an empty item gone), or one a level out.
fn reader_oracle(before: &str, proposal: &Proposal, after: &str) -> Result<(), String> {
    let (free_before, free_after) = match &proposal.declared {
        Declared::Style { before, after, .. } => (Some(before), Some(after)),
        _ => (None, None),
    };
    let (mut old, mut new) = (shown_of(before, free_before), shown_of(after, free_after));
    let fault = |what: &str, old: &dyn std::fmt::Debug, new: &dyn std::fmt::Debug| {
        Err(format!(
            "{:?} on {before:?} gave {after:?}: the {what} changed: {old:?} became {new:?}",
            proposal.declared
        ))
    };
    if proposal.declared == Declared::Pair {
        for shown in [&mut old, &mut new] {
            shown.words.retain(|c| c != '*');
            shown.looks.retain(|(c, ..)| *c != '*');
            shown.blocks.retain(|block| block != "rule");
        }
    }
    if old.links != new.links {
        return fault("links", &old.links, &new.links);
    }
    if old.blocks != new.blocks {
        return fault("blocks", &old.blocks, &new.blocks);
    }
    if old.words != new.words {
        return fault("words", &old.words, &new.words);
    }
    // The looks: the same, but a style key's words, which all have its mark on after it (or
    // off, but where marks of their own hold it), and at least one of which changed.
    let styled = match &proposal.declared {
        Declared::Style { strong, on, .. } => Some((*strong, *on)),
        _ => None,
    };
    let mark = |look: &Look, strong: bool| if strong { look.strong } else { look.emphasis };
    let mut changed = false;
    for ((c, was, held), (_, is, held_now)) in old.looks.iter().zip(&new.looks) {
        match styled {
            Some((strong, on)) if *held || *held_now => {
                // Words with marks of their own inside the key's keep their style when the
                // key's marks go.
                let kept = !on && mark(was, strong) == mark(is, strong);
                if !(*held && *held_now) || !(mark(is, strong) == on || kept) {
                    return fault(&format!("look of {c:?}"), was, is);
                }
                changed |= mark(was, strong) != mark(is, strong);
            }
            _ if was != is => return fault(&format!("look of {c:?}"), was, is),
            _ => {}
        }
    }
    if styled.is_some() && !changed {
        return fault("key's words", &old.looks, &new.looks);
    }
    let depths = |items: &[(usize, Option<u64>)]| {
        let mut depths: Vec<usize> = items.iter().map(|(depth, _)| *depth).collect();
        depths.sort_unstable();
        depths
    };
    let (was, now) = (depths(&old.items), depths(&new.items));
    let agrees = match proposal.declared {
        Declared::NewItem => {
            now.len() == was.len() + 1 && was.iter().all(|depth| now.contains(depth))
        }
        Declared::ItemGone => {
            was.len() == now.len() + 1 && now.iter().all(|depth| was.contains(depth))
        }
        Declared::ItemOut => {
            was.len() == now.len()
                && was.iter().zip(&now).filter(|(a, b)| a != b).count() <= 1
                && was.iter().sum::<usize>() == now.iter().sum::<usize>() + 1
        }
        _ => old.items == new.items,
    };
    if !agrees {
        return fault("list items", &old.items, &new.items);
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

    /// B3 and the guard: Ctrl+B or Ctrl+I does nothing, or the Reader shows its result as it
    /// showed the words before, changed by the key's style alone (`reader_oracle`); twice
    /// gives back the exact words, and the exact selection when the first press put the marks
    /// in.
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
        if let Some((once, proposal)) = apply(key, &source, selection.clone(), reversed) {
            if let Err(fault) = reader_oracle(&source, &proposal, &once) {
                prop_assert!(false, "{}", fault);
            }
            let after = proposal.edit.after;
            prop_assert!(once.is_char_boundary(after.anchor.get()));
            prop_assert!(once.is_char_boundary(after.head.get()));
            let Some((twice, again)) = apply(key, &once, after.range(), after.reversed()) else {
                return Err(TestCaseError::fail(format!(
                    "the second press does nothing: {key:?} on {source:?} {selection:?} gave {once:?}"
                )));
            };
            prop_assert_eq!(&twice, &source, "twice gives back the words");
            if once.len() > source.len() {
                let back = again.edit.after;
                prop_assert_eq!(back.range(), selection.clone(), "twice gives back the selection");
                prop_assert_eq!(
                    back.reversed(),
                    reversed && !selection.is_empty(),
                    "twice gives back the selection's direction"
                );
            }
        }
    }

    /// Issue 1217 and the guard: on a note with `%%` marks (comments over blocks, one left
    /// open), Ctrl+B and Ctrl+I give one answer in both tiers (`guarded`).
    #[test]
    fn a_mark_key_reads_comments_in_both_tiers(
        source in commented(),
        picks in (any::<usize>(), any::<usize>()),
        aimed in any::<bool>(),
        strong in any::<bool>(),
    ) {
        let key = if strong { MarkdownKey::Strong } else { MarkdownKey::Emphasis };
        let (a, b) = (spot(&source, picks.0, aimed), spot(&source, picks.1, aimed));
        guarded(key, &source, a.min(b)..a.max(b), false);
    }

    /// A and the guard: for every caret, Enter is the native line break (`None`), or it changes
    /// only the caret's line, the Reader shows its result as it showed the words before but for
    /// the list or quote it declares (`reader_oracle`), and the parse's items change by one
    /// item in the same list at the same depth (an empty item: one fewer, or one level out;
    /// `reader_agrees`); the caret is after the new line's marks, or at the end of the emptied
    /// line.
    #[test]
    fn enter_changes_only_the_carets_line(
        source in prop_oneof![note(), listy(), layouts()],
        pick in any::<usize>(),
        aimed in any::<bool>(),
    ) {
        let at = spot(&source, pick, aimed);
        if let Some((after, proposal)) = apply(MarkdownKey::Enter, &source, at..at, false) {
            let caret = proposal.edit.after.range();
            if let Err(fault) = reader_oracle(&source, &proposal, &after) {
                prop_assert!(false, "{}", fault);
            }
            let Replacement { range, text, .. } = &proposal.edit;
            let (start, end) = (line_start(&source, at), line_end(&source, at));
            prop_assert!(start <= range.start && range.end <= end, "inside the caret's line");
            prop_assert_eq!(&after[..range.start], &source[..range.start], "no byte before the line changes");
            prop_assert_eq!(&after[range.start + text.len()..], &source[range.end..], "no byte after the line changes");
            if text.starts_with('\n') {
                if text.matches('\n').count() == 2 {
                    prop_assert_eq!(range.clone(), start..at, "a blank before the marker and a break at the caret");
                    prop_assert!(text.starts_with(&format!("\n{}\n", &source[start..at])), "the original marker stays");
                } else {
                    prop_assert_eq!(range.clone(), at..at, "A1 puts in a break at the caret");
                }
            } else {
                prop_assert_eq!(range.clone(), start..end, "A2 rewrites the caret's line");
            }
            let mark_end = range.start + text.len();
            prop_assert_eq!(caret, mark_end..mark_end, "the caret is after the marks Enter wrote");
            if let Err(fault) = reader_agrees(&source, &proposal, &after) {
                prop_assert!(false, "{}", fault);
            }
        }
    }
}

/// The reviews' cases (issue 999): each changed what the Reader shows beyond what its rule
/// declares, so the key does nothing; and a mark key's second press gives back the words.
#[test]
fn the_reader_refuses_what_its_rule_does_not_declare() {
    use MarkdownKey::{Emphasis, Enter, Strong};
    for (key, before) in [
        // The link would go over a line break: the Reader shows it as words.
        (Enter, "> Cast [[Fireball|the ‸blast]] now."),
        // `&amp;` would no longer be one character.
        (Strong, "D&«amp»;D"),
        // The list would start at 1, not 7.
        (Enter, "7. ‸\n1. Go south"),
        // The empty pair would be a rule for a moment: the bold name would no longer be the
        // table's caption, and would link to Lookup.
        (
            Strong,
            "**Fireball**\n‸\n| Roll | Effect |\n|---|---|\n| 1 | Miss |",
        ),
        (
            Strong,
            "**Fireball**\n\n‸\n\n| Roll | Effect |\n|---|---|\n| 1 | Miss |",
        ),
        // The figure's brackets would show in its caption.
        (Emphasis, "*The keep* ([«image»](https://a/map.png))"),
        // The same with its art still to load: the figure is in the words all the same.
        (Emphasis, "*The keep* ([«image»](https://b/map.png))"),
        // The link would no longer open its file: its destination is no word the Reader shows.
        (Strong, "[the ford](«ferry».md)"),
    ] {
        assert_eq!(press(key, before), None, "{key:?} on {before:?}");
    }
    // The rule proposes each of them: the Reader is what refuses.
    for (key, before) in [
        (Enter, "7. ‸\n1. Go south"),
        (Strong, "D&«amp»;D"),
        (Strong, "[the ford](«ferry».md)"),
        (Emphasis, "*The keep* ([«image»](https://b/map.png))"),
    ] {
        let (words, selection) = marked(before);
        assert!(
            markdown_key(key, &words, selection, false).is_some(),
            "{before:?}"
        );
    }
    // An edit no rule makes, declared as a style: words the Reader does not show (a link's
    // title) are no style, and a destination never changes, though the words styled do. The
    // guard refuses both; the oracle, by its own reading of the looks, refuses the first.
    let ask = |words: &str, range: Range<usize>, text: &str, styled: Range<usize>| {
        let mut edited = words.to_owned();
        edited.replace_range(range.clone(), text);
        let at = |words: &str, part: &str| words.find(part).expect("in the words");
        let declared = Declared::Style {
            before: styled.clone(),
            after: at(&edited, &words[styled.clone()])
                ..at(&edited, &words[styled.clone()]) + styled.len(),
            strong: true,
            on: true,
        };
        // The selections of a rule's own proposal on the words: the guard reads only the edit.
        let Some(Proposal {
            edit: Replacement { before, after, .. },
            ..
        }) = markdown_key(MarkdownKey::Strong, words, styled.clone(), false)
        else {
            panic!("the rule styles {styled:?} of {words:?}");
        };
        let proposal = Proposal {
            edit: Replacement {
                range,
                text: text.to_owned(),
                before,
                after,
            },
            declared,
        };
        (
            INDEX.with(|index| accepts(words, &proposal, Some(index), None, &art, None)),
            reader_oracle(words, &proposal, &edited),
        )
    };
    let titled = "[the ford](ferry.md \"the old ford\")";
    let title = titled.find("old").expect("a title");
    let (accepted, oracle) = ask(titled, title..title + 3, "**old**", title..title + 3);
    assert!(!accepted, "a link's title is no word the Reader shows");
    assert!(
        oracle.is_err(),
        "the oracle sees that no shown word changed its look"
    );
    let linked = "[the ford](ferry.md)";
    assert!(
        !ask(linked, 1..15, "**the ford**](**ferry", 1..9).0,
        "a destination keeps its words"
    );
    // A mark key's second press puts back what the first took away, a hard break after the
    // words too.
    for before in [
        "**«Fireball»**  \nfollows",
        "«**Fireball**  »\nfollows",
        "**«Fireball»**\nfollows",
        "**«Fireball»**",
        "> **«Fireball»**  \n> follows",
        "- **«Fireball»**  \n  follows",
        "«> - [x] **Fireball**  »\n  follows",
    ] {
        let (words, selection) = marked(before);
        let (once, proposal) =
            apply(Strong, &words, selection.clone(), true).expect("the first press acts");
        let after = proposal.edit.after;
        let (twice, _) = apply(Strong, &once, after.range(), after.reversed())
            .unwrap_or_else(|| panic!("the second press on {once:?} acts"));
        assert_eq!(twice, words, "{before:?}");
    }
}

/// A key on a long note: the Reader prepares the top-level blocks that hold the edit, before and
/// after it, and the one on each side of them, and no other.
#[test]
fn a_key_on_a_long_note_prepares_the_blocks_that_hold_it() {
    // A comment in each day's heading: one that runs over no block keeps the bytes small.
    let day = "## Day %%x%%\n\nThe party met **Fireball** at the [[Bridge|old bridge]].\n\n- one\n- [ ] a task\n\n> A quote\n\n| Roll | Effect |\n|---|---|\n| 1 | Miss |\n\n";
    let note = day.repeat(400);
    let middle = note.len() / 2;
    let item = middle + note[middle..].find("- one").expect("an item") + "- one".len();
    let party = middle + note[middle..].find("party").expect("words");
    // The block that holds the edit, and one on each side of it.
    for (key, selection, held) in [
        (
            MarkdownKey::Enter,
            item..item,
            "The party met **Fireball** at the [[Bridge|old bridge]].\n\n- one\n- [ ] a task\n\n> A quote\n",
        ),
        (
            MarkdownKey::Strong,
            party..party + 5,
            "## Day %%x%%\n\nThe party met **Fireball** at the [[Bridge|old bridge]].\n\n- one\n- [ ] a task\n",
        ),
    ] {
        PREPARED.with(|prepared| prepared.set(0));
        assert!(
            guarded(key, &note, selection, false).is_some(),
            "{key:?} acts on the long note"
        );
        // `guarded` asks both tiers: the whole note once, before and after, and the held block.
        let whole = 2 * note.len();
        let prepared = PREPARED.with(std::cell::Cell::get) - whole;
        assert!(
            prepared <= 2 * (held.len() + 12),
            "{key:?} prepares the block that holds the edit: {prepared} bytes, not {}",
            note.len()
        );
    }
    // A stray `%%` pairs each block's mark with the next block's: one chain of comments over the
    // whole note, which the bytes must hold. Finding them looks at each link once or a few
    // times, not at every block and comment for each link.
    let links = 2000;
    let note = format!(
        "%%\n\n{}%%\n\n- Vault\n- Trap",
        "p %%c%% q\n\n".repeat(links)
    );
    let trap = note.find("Trap").expect("an item");
    LOOKED.with(|looked| looked.set(0));
    let proposal = guarded(MarkdownKey::Strong, &note, trap..trap + 4, false);
    assert!(proposal.is_some(), "Strong acts after the chain");
    let looked = LOOKED.with(std::cell::Cell::get);
    assert!(
        looked <= 200 * links,
        "the guard looks at {looked} blocks and comments for {links} links"
    );
}

/// Every byte selection of short words, each key, each direction: the selection after an edit
/// is on character boundaries of its result.
#[test]
fn a_key_leaves_its_selection_on_characters() {
    for words in [
        "",
        "a",
        "漢",
        "🗝",
        "e\u{301}",
        "> é",
        "- 🗝钥匙",
        "É &amp; é",
    ] {
        for a in (0..=words.len() + 1).chain([usize::MAX]) {
            for b in (0..=words.len() + 1).chain([usize::MAX]) {
                for key in [
                    MarkdownKey::Enter,
                    MarkdownKey::Strong,
                    MarkdownKey::Emphasis,
                ] {
                    for reversed in [true, false] {
                        if let Some((after, proposal)) = apply(key, words, a..b, reversed) {
                            let range = proposal.edit.after.range();
                            assert!(
                                after.get(range).is_some(),
                                "the selection after the key is on characters: {words:?} {a}..{b} {key:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A URL pasted over words: the Reader draws the one link it proposes, with the selected words
/// as its label and the URL as its target, or the paste goes in as text. Each refusal stands
/// beside a paste in the same words that the Reader takes.
#[test]
fn a_pasted_link_is_the_one_link_the_reader_draws() {
    use splat_content_ui::note_editor::markdown_keys::link_over;
    let url = "https://example.com/gåte";
    // The words after the paste, where the Reader agrees.
    let paste = |words: &str, selected: &str| {
        let start = words.find(selected).unwrap();
        let proposal = link_over(words, start..start + selected.len(), false, url)?;
        accepts_link(words, &proposal, None, None, &art, None).then(|| {
            let Replacement { range, text, .. } = &proposal.edit;
            let mut after = words.to_owned();
            after.replace_range(range.clone(), text);
            after
        })
    };
    // The label and the target the Reader gets.
    let links = |words: &str| -> Vec<(String, LinkTarget)> {
        let prepared = parse::prepare(
            words,
            &Inputs {
                index: None,
                art: &art,
                ..Inputs::reader(Source::Written)
            },
        );
        prepared
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(paragraph) => Some(paragraph),
                _ => None,
            })
            .flat_map(|paragraph| {
                paragraph.links.iter().map(|link| {
                    (
                        paragraph.words.text[link.range.clone()].to_owned(),
                        link.target.clone(),
                    )
                })
            })
            .collect()
    };
    let target = LinkTarget::Url(url.to_owned());
    let words = "Café 🐉 by the old gate. See [Gate](https://example.com/old) now.";
    let linked = paste(words, "the old gate").expect("plain words take the link");
    assert_eq!(
        links(&linked),
        [
            ("the old gate".to_owned(), target.clone()),
            (
                "Gate".to_owned(),
                LinkTarget::Url("https://example.com/old".to_owned())
            )
        ]
    );
    let styled = paste(words, "Café 🐉").expect("words with an emoji take the link");
    assert_eq!(links(&styled)[0], ("Café 🐉".to_owned(), target.clone()));
    // Inside a link: the old link would break.
    assert_eq!(paste(words, "Gate"), None);
    // A bracket in the words cuts the label short.
    let bracket = "The gate] and the [road.";
    assert_eq!(paste(bracket, "gate] and"), None);
    assert!(paste(bracket, "and the").is_some());
}
