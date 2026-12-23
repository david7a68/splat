use super::*;
use crate::note_editor::markdown_keys::MarkdownKey::{
    Emphasis, Enter, Level, Nest, Strong, Unmark, Unnest,
};
use crate::note_editor::markdown_keys::{MarkdownKey, markdown_key};

/// `‸` is the caret, `«` and `»` the ends of a selection.
fn press(key: MarkdownKey, marked: &str) -> Option<String> {
    let words = marked.replace(['‸', '«', '»'], "");
    let start = marked.find(['‸', '«']).unwrap();
    let end = marked.find('»').map_or(start, |end| end - '«'.len_utf8());
    let proposal = markdown_key(key, &words, start..end, false)?;
    if !accepts(&words, &proposal) {
        return None;
    }
    let mut after = applied(&words, &proposal.edit);
    let selected = proposal.edit.after.range();
    if selected.is_empty() {
        after.insert(selected.start, '‸');
    } else {
        after.insert(selected.end, '»');
        after.insert(selected.start, '«');
    }
    Some(after)
}

#[test]
fn keys_change_only_what_they_say() {
    let cases = [
        (Enter, "- o‸ne", Some("- o\n- ‸ne")),
        (Enter, "9) nine‸", Some("9) nine\n10) ‸")),
        (Enter, "- [x] do‸ne", Some("- [x] do\n- [ ] ‸ne")),
        (Enter, "> > a‸\n> > b", Some("> > a\n> > ‸\n> > b")),
        (Enter, "- on«e tw»o", Some("- on\n- ‸o")),
        (Enter, "- one\n- ‸\n- three", Some("- one\n\n‸\n\n- three")),
        (Enter, "> quote\n> ‸", Some("> quote\n\n‸")),
        (Enter, "1. a\n   - b\n   - ‸", Some("1. a\n   - b\n2. ‸")),
        (Enter, "- > ‸", Some("- ‸")),
        (Enter, "- ash\n\t+ birch‸", Some("- ash\n\t+ birch\n\t+ ‸")),
        (Enter, "Pond\n- ‸fish", Some("Pond\n\n- \n- ‸fish")),
        (Enter, "- a\n\n  b‸", Some("- a\n\n  b\n- ‸")),
        (Enter, "7. ‸\n1. Go south", Some("‸\n\n1. Go south")),
        (Enter, "> - a\n> - ‸", Some("> - a\n>\n> ‸")),
        (Enter, "3) three‸\n4) four", Some("3) three\n4) ‸\n4) four")),
        (Enter, "- - ash‸\n\n\t* fir", None),
        (Enter, "- item\n  - ‸\n\n  tail", None),
        (Enter, "‸- one", None),
        (Enter, "plain words‸", None),
        (Enter, "- «one\n- two»", None),
        (Enter, "```\n- one‸\n```", None),
        (Enter, "| - a‸ | b |\n| --- | --- |", None),
        (Enter, "<!-- - one‸ -->", None),
        (Enter, "- Watch‸\n\n    Bring a torch.", None),
        (Enter, "- Map‸\n  [map]: camp\n\nSee [map]", None),
        (Nest, "- ash\n- bi‸rch", Some("- ash\n  - bi‸rch")),
        (Nest, "1. ash\n2. birch‸", Some("1. ash\n   1. birch‸")),
        (Unnest, "- ash\n  - birch‸", Some("- ash\n- birch‸")),
        (Unmark, "1. [x] ‸ash", Some("1. ‸ash")),
        (Unmark, "Ash\n## ‸Oak ##\nElm", Some("Ash\n\n‸Oak\n\nElm")),
        (Unmark, "‸Oak\nand elm\n---", Some("‸Oak\nand elm")),
        (Unmark, "## ‸", Some("‸")),
        (Unmark, "- ## ‸Oak\n\n  Elm", Some("- ‸Oak\n\n  Elm")),
        (Unmark, "> ## ‸Oak", Some("> ‸Oak")),
        // The words of a heading can look like an item.
        (
            Unmark,
            "## ‸12. The hall\n- Ash",
            Some("‸12. The hall\n\n- Ash"),
        ),
        (Unmark, "## ‸<!--\n\nOak -->", None),
        (
            Unmark,
            "Fir\n> ‸Ash\nand elm\n>\n> - oak\nBirch",
            Some("Fir\n\n‸Ash\nand elm\n\n- oak\nBirch"),
        ),
        (
            Unmark,
            "> > ‸Ash\n> > Elm\n>\n> Oak",
            Some("> ‸Ash\n> Elm\n>\n> Oak"),
        ),
        (
            Unmark,
            "- > ‸Ash\n  > Elm\n- Oak",
            Some("- ‸Ash\n  Elm\n\n- Oak"),
        ),
        (
            Unmark,
            "> [!warning]- ‸Ice\n> Thin.\n> > Cold.",
            Some("‸Ice\nThin.\n> Cold."),
        ),
        (Unmark, "> ‸", Some("‸")),
        (
            Unmark,
            "- ash\n  - ‸elm\n    - fir",
            Some("- ash\n- ‸elm\n  - fir"),
        ),
        (
            Level(0),
            "> 3. ‸ash\n>    - elm\n> 4. fir",
            Some("> ‸ash\n> - elm\n>\n> 4. fir"),
        ),
        (
            Level(0),
            "- ash\n  - ‸elm\n    - fir\n\n  tail",
            Some("- ash\n\n  ‸elm\n  - fir\n\n  tail"),
        ),
        (
            Level(0),
            "> - ash\n>   - ‸elm\n>\n>     oak\n> - fir",
            Some("> - ash\n>\n>   ‸elm\n>\n>   oak\n>\n> - fir"),
        ),
        (Level(0), "> ash\n> e‸lm", Some("‸ash\nelm")),
        (Level(0), "plain words‸", None),
        (Level(2), "a‸sh", Some("## ‸ash")),
        (Level(3), "# a‸sh ##", Some("### ‸ash")),
        (Level(2), "a‸sh\n===", Some("## ‸ash")),
        (Level(2), "ash\ne‸lm\nfir", Some("ash\n## ‸elm\nfir")),
        (Level(2), "> - a‸sh\n> - elm", Some("> - ## ‸ash\n> - elm")),
        (Level(2), "‸", Some("## ‸")),
        (Level(2), "a‸sh\nelm\n===", None),
        (Level(2), "- [ ] a‸sh", None),
        (Level(2), "> [!note] a‸sh", None),
        (Level(2), "```\na‸sh\n```", None),
        (Level(2), "| a‸ | b |\n| --- | --- |", None),
        // Without the mark, the rows would be a table that hides the last cell.
        (Level(0), "- ‸ash\n| A |\n| --- |\n| a | b |", None),
        (
            Nest,
            "- one\n- two‸\n  <!-- a\n  b -->",
            Some("- one\n  - two‸\n    <!-- a\n    b -->"),
        ),
        (
            Nest,
            "- Vault\n- Trap‸\n\n      fire()",
            Some("- Vault\n  - Trap‸\n\n        fire()"),
        ),
        (
            Nest,
            "- one\n- two‸\n  ```\n   x\n  y\n  ```",
            Some("- one\n  - two‸\n    ```\n     x\n    y\n    ```"),
        ),
        (Nest, "- one\n- two‸\n  ```\n \tx\n  ```", None),
        (Strong, "a« word »b", Some("a« **word** »b")),
        (Strong, "«- [ ] task»", Some("«- [ ] **task»**")),
        (Strong, "a «**word**» b", Some("a «word» b")),
        (Emphasis, "**«word»**", Some("***«word»***")),
        (Strong, "***«word»***", Some("*«word»*")),
        (Strong, "a ‸b", Some("a **‸**b")),
        (Strong, "a **‸**b", Some("a ‸b")),
        (Strong, "‸", Some("**‸**")),
        (Emphasis, "*‸**", None),
        (Emphasis, "Pond\n\n*‸* *", None),
        (Emphasis, "<https://x.org‸>", None),
        (Strong, "**«- **»", None),
        (Strong, "«a\n\nb»", None),
        (Emphasis, "    «code»", None),
        (Strong, "| «a» | b |\n| --- | --- |", None),
        (Strong, "[the «ford](ferry».md)", None),
        (Strong, "[the ford](«ferry».md)", None),
        (Strong, "[[«Ford»|Stone Bridge]]", None),
        (Strong, "[[Ford|«Bridge»]]", Some("[[Ford|**«Bridge»**]]")),
        (Strong, "D&«amp»;D", None),
        (Strong, "«Gate\n---»", None),
        (Strong, "«word\n\n#   \n»", Some("**«word**\n\n#   \n»")),
        // Words that the Reader hides, or shows as they are written, take no marks.
        (Strong, "[the ford](ferry.md \"«High» road\")", None),
        (Strong, "[a]\n\n[a]: ferry.md \"«High» road\"", None),
        (Strong, "[a]\n\n[a]: ferry.md \"‸High road\"", None),
        (Strong, "[a]\n\n[a]: b\n\n[a]: c \"«High» road\"", None),
        (Strong, "«Ash\n\n[a]: b \"High» road\"\n\n[a]", None),
        (Strong, "«Ash\n[a]: b\n\n[a]: b \"High» road\"\n\n[a]", None),
        (Strong, "[a]\n\n[a]: b\n\n[a]: c \"‸High road\"", None),
        (Strong, "A %%hidden «word» here%% end", None),
        (Emphasis, "A %%hidden ‸word%% end", None),
        (Emphasis, "«A %%hidden» word%% end", None),
        (
            Emphasis,
            "«A %%hidden%% word»",
            Some("*«A %%hidden%% word»*"),
        ),
        (Strong, "> [!«note»] Title", None),
        (Strong, "> «[!note] Title»", None),
        (Strong, "> [!no‸te] Title", None),
        (Strong, "> [!note] «Title»", None),
        (
            Strong,
            "> [!note] Title\n> «The» bell",
            Some("> [!note] Title\n> **«The»** bell"),
        ),
    ];
    let faults: Vec<_> = cases
        .iter()
        .map(|(key, before, after)| (key, before, press(*key, before), after))
        .filter(|(_, _, got, after)| got.as_deref() != **after)
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
}
