use super::super::tests::Doc;
use super::super::{Follow, NoteModel, SeatByte, Taken, ViewSelection};
use super::*;
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Write {
    /// The DM types `words` at a place in the open block.
    Type(usize, String),
    /// The DM deletes back from a place.
    Delete(usize),
    /// The caret moves.
    Move(usize),
    /// The app's own write: `words` in at a place, with or without a caret after them.
    Own(usize, String, bool),
    /// An act's write, or words from the file.
    Reset(usize),
    Undo,
    Redo,
}

fn write() -> impl Strategy<Value = Write> {
    prop_oneof![
        (any::<usize>(), "[a-c ü\n]{1,3}").prop_map(|(at, w)| Write::Type(at, w)),
        any::<usize>().prop_map(Write::Delete),
        any::<usize>().prop_map(Write::Move),
        (any::<usize>(), "[d-f\r\n]{0,4}", any::<bool>()).prop_map(|(a, w, c)| Write::Own(a, w, c)),
        any::<usize>().prop_map(Write::Reset),
        Just(Write::Undo),
        Just(Write::Redo),
    ]
}

fn floor(text: &str, at: usize) -> usize {
    floor_boundary(text, at % (text.len() + 1))
}

/// Type or delete in the open block, as the text area would.
fn edit_view(doc: &mut Doc, at: usize, words: &str, back: bool) {
    doc.model.open();
    let view = doc.model.view().unwrap();
    let text = view.text.to_owned();
    let at = floor(&text, at);
    let (from, put) = if back {
        let len = text[..at].chars().next_back().map_or(0, char::len_utf8);
        (at - len, "")
    } else {
        (at, words)
    };
    let edited = format!("{}{put}{}", &text[..from], &text[at..]);
    let caret = SeatByte::new(from + put.len());
    doc.take(
        &edited,
        ViewSelection {
            anchor: caret,
            head: caret,
        },
    );
    doc.model.settle();
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 400,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// D1: whatever the order of the draft's writes (the DM's edits from a view, the app's own
    /// writes, acts and loads, Undo and Redo), the history's steps replay to the words, and the
    /// view caches exactly the draft's words.
    #[test]
    fn the_history_replays_to_the_words(
        source in "[a-z \n]{0,30}",
        writes in prop::collection::vec(write(), 1..40),
    ) {
        let mut doc = Doc::new(&source);
        for write in writes {
            match write {
                Write::Type(at, words) => edit_view(&mut doc, at, &words, false),
                Write::Delete(at) => edit_view(&mut doc, at, "", true),
                Write::Move(at) => {
                    let at = floor(doc.model.source(), at);
                    doc.model.set_selection(doc.model.caret(at));
                }
                Write::Own(at, words, caret) => {
                    let at = floor(&doc.words, at);
                    let new = format!("{}{words}{}", &doc.words[..at], &doc.words[at..]);
                    let end = at + words.len();
                    doc.own(&new, caret.then_some((end..end, false)));
                }
                Write::Reset(at) => {
                    let at = floor(&doc.words, at);
                    let new = doc.words[..at].to_owned();
                    doc.reset(&new);
                }
                Write::Undo => {
                    doc.undo();
                }
                Write::Redo => {
                    doc.redo();
                }
            }
            prop_assert!(doc.versions.replays(&doc.words), "the steps replay to {:?}", doc.words);
            prop_assert_eq!(doc.words.as_str(), doc.model.source());
            prop_assert!(!doc.words.contains('\r'));
        }
    }

    /// An outside change is read line by line (`changes_between`): its changes, applied in
    /// order, make the newer words from the older, whatever lines repeat or move. The runs of
    /// lines are the shortest edit: as many lines gone and come as the longest run of lines
    /// both words hold in order leaves.
    #[test]
    fn the_changes_between_two_words_make_the_newer(
        old in "[ab\n]{0,16}",
        new in "[ab\n]{0,16}",
    ) {
        let (old_lines, new_lines): (Vec<&str>, Vec<&str>) =
            (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
        let mut longest = vec![vec![0usize; new_lines.len() + 1]; old_lines.len() + 1];
        for x in (0..old_lines.len()).rev() {
            for y in (0..new_lines.len()).rev() {
                longest[x][y] = if old_lines[x] == new_lines[y] {
                    longest[x + 1][y + 1] + 1
                } else {
                    longest[x + 1][y].max(longest[x][y + 1])
                };
            }
        }
        let LineHunks::Found(hunks) = line_hunks(&old_lines, &new_lines) else {
            panic!("a short note is compared whole");
        };
        let edited: usize = hunks.iter().map(|(was, now)| was.len() + now.len()).sum();
        prop_assert_eq!(
            edited,
            old_lines.len() + new_lines.len() - 2 * longest[0][0],
            "the shortest edit: {:?}", hunks
        );
        let changes = changes_between(&old, &new);
        let mut words = old.clone();
        for change in &changes {
            prop_assert!(change.old + change.new > 0, "{:?}", changes);
            words.replace_range(change.at..change.at + change.old, &new[change.at..change.at + change.new]);
        }
        prop_assert_eq!(words, new);
    }
}

/// A second view of the same note, drawn later (the Notes panel after the page): it catches up
/// by the logged changes, its selection on the same words; one further behind than the log takes
/// the words whole, its selection clipped. An edit from it at its old revision is refused, and
/// changes nothing.
#[test]
fn a_view_behind_catches_up_by_changes() {
    let mut doc = Doc::new("Ash road\n\nBirch grove\n");
    let mut other = NoteModel::new(doc.words.clone());
    let at = doc.at;
    let birch = doc.words.find("Birch").unwrap();
    other.set_selection(other.select(birch..birch + 5, true));
    // The page types before the word, then the app writes after it.
    edit_view(&mut doc, 3, " old", false);
    let words = format!("{}Cedar.\n", doc.words);
    doc.own(&words, None);
    let snapshot = doc.snapshot();
    let changes = path(&snapshot, at, None).expect("the log reaches the old revision");
    assert_eq!(changes.len(), 2);
    other.follow(&snapshot.words, Follow::Changes(&changes));
    let selection = other.selection().unwrap();
    assert_eq!(
        &other.source()[selection.range()],
        "Birch",
        "the same words"
    );
    assert!(selection.reversed(), "and the same direction");
    // An edit made at the old revision is carried to its place now, as the view's selection is
    // (`Change::covering`): the page's typing changed the bytes it replaced ("Ash" lies inside
    // that change), so they stay, and its new text goes in at the change's end, once.
    let edit = Edit::Replace {
        cell: false,
        range: 0..3,
        text: "Elm".into(),
        before: selection,
        after: selection,
        joining: Joining::Continues,
    };
    let applied = doc.versions.edit(&mut doc.words, at, edit);
    assert!(applied.carried);
    assert_eq!(doc.words, "Ash oldElm road\n\nBirch grove\nCedar.\n");
    // Y6: a step (Ctrl+Z) states its selection only to the view that asked for it; another
    // view's selection moves with the bytes the step changed, and stays on its words.
    let before = doc.versions.revision();
    let mut other = NoteModel::new(doc.words.clone());
    let birch = doc.words.find("Birch").unwrap();
    other.set_selection(other.select(birch..birch + 5, false));
    assert!(doc.undo());
    let snapshot = doc.snapshot();
    let asked = path(&snapshot, before, Some(snapshot.revision)).unwrap();
    assert!(
        asked.iter().any(|(_, stated)| stated.is_some()),
        "Y6: the asking view takes the step's selection"
    );
    let changes = path(&snapshot, before, None).unwrap();
    assert!(
        changes.iter().all(|(_, stated)| stated.is_none()),
        "Y6: no stated selection for another view"
    );
    other.follow(&snapshot.words, Follow::Changes(&changes));
    let selection = other.selection().unwrap();
    assert_eq!(
        &other.source()[selection.range()],
        "Birch",
        "Y6: its own words"
    );
    assert!(doc.redo());
    // A sync inserts words immediately before a selected word. Whether its new frame
    // arrived before the typing or just after it, the same selected letters are replaced.
    let mut suffix = Doc::new("The reed.");
    let base = suffix.at;
    let selection = Selection::of(4..8, false);
    let synced = "The tall reed.";
    suffix.reset(synced);
    let (change, _) = path(&suffix.snapshot(), base, None).unwrap()[0];
    assert_eq!(&synced[change.kept(selection).range()], "reed");
    suffix.versions.edit(
        &mut suffix.words,
        base,
        Edit::Replace {
            cell: false,
            range: 4..8,
            text: "fir".into(),
            before: selection,
            after: Selection::of(7..7, false),
            joining: Joining::AfterMove,
        },
    );
    assert_eq!(
        suffix.words, "The tall fir.",
        "the surviving selection was replaced"
    );
    // A sync changes both sides of the selection on one line. The composition still
    // replaces exactly its word, even when the prefix changes byte length.
    let mut middle = Doc::new("A kite X");
    let base = middle.at;
    let selection = Selection::of(2..6, false);
    middle.reset("Élan kite Y");
    middle.versions.edit(
        &mut middle.words,
        base,
        Edit::Replace {
            cell: false,
            range: selection.range(),
            text: "楓".into(),
            before: selection,
            after: Selection::of(5..5, false),
            joining: Joining::AfterMove,
        },
    );
    assert_eq!(
        middle.words, "Élan 楓 Y",
        "the word between two changes on one line stayed selected"
    );
    // Issue 988: a letter typed over a selection is the input's replacement, never a reading
    // of the words before and after (here they share the letter, so a reading would say the
    // letters before it were deleted). A sync that changed the selected bytes keeps its words,
    // and the typed letter lands at the change's end.
    let mut typed = NoteModel::new("red");
    typed.set_selection(typed.select(0..3, false));
    let Taken::Edited(edit) = typed.take_view("d", ViewSelection::of(1..1, false), Some(0..3))
    else {
        panic!("the text area replaced its selection");
    };
    let mut synced = Doc::new("red");
    let base = synced.at;
    synced.reset("reAd");
    synced.versions.edit(&mut synced.words, base, edit);
    // A paste of the selected word over itself is still the input's replacement: the bytes
    // are the same, and it goes to the draft. A sync that rewrote the word keeps its words, and
    // the pasted word lands at the change's end.
    let mut pasted = NoteModel::new("A red kite.");
    pasted.set_selection(pasted.select(2..5, false));
    let Taken::Edited(edit) =
        pasted.take_view("A red kite.", ViewSelection::of(5..5, false), Some(2..5))
    else {
        panic!("a reported replacement is an edit, whatever its bytes");
    };
    let mut rewritten = Doc::new("A red kite.");
    let base = rewritten.at;
    rewritten.reset("A blue kite.");
    rewritten.versions.edit(&mut rewritten.words, base, edit);
    assert_eq!(
        rewritten.words, "A bluered kite.",
        "the synced word, and the pasted one after it"
    );
    assert_eq!(
        synced.words, "reAdd",
        "the synced words, and the typed letter"
    );
    // Further behind than the log: no way, so the words come whole.
    let old = doc.at;
    for _ in 0..=LOG {
        let words = format!("{}x", doc.words);
        doc.own(&words, None);
    }
    assert_eq!(path(&doc.snapshot(), old, None), None);
}

/// The Notes panel's rule in these tests: the first line that is exactly the heading.
fn heading(words: &str) -> usize {
    words
        .match_indices("## What happened")
        .find(|(at, _)| {
            (*at == 0 || words[..*at].ends_with('\n'))
                && words[at + 16..].chars().next().is_none_or(|c| c == '\n')
        })
        .map_or(0, |(at, _)| at)
}

/// A view of the note's part: the model of `doc`'s words, with the rule.
fn part_view(doc: &mut Doc) {
    doc.model = NoteModel::new(doc.words.clone())
        .with_part(crate::note_editor::PartRule::ToTheEnd(heading));
}

/// The Notes panel's window on the note is read from the words and the selection, never kept:
/// the part's start by the rule, or the caret's block when that is higher. A write above the
/// part, a whole-note write and its Undo, one replacement across the heading: the window is
/// where the heading is in the words now. The caret never goes above it by a move of the DM's;
/// nothing moves the caret when the window changes.
#[test]
fn a_window_follows_the_words_and_holds_the_caret() {
    // A whole page, and a panel whose heading has gone. The old head is inside the
    // replacement glyph and must clip to its first byte. Identical words keep the selection.
    for panel in [false, true] {
        let mut doc = Doc::new("## What happened\n123456789\n");
        if panel {
            part_view(&mut doc);
        }
        doc.model.set_selection(doc.model.select(2..5, false));
        doc.model.follow(&doc.words, Follow::Whole);
        assert_eq!(doc.model.selection().unwrap().range(), 2..5);
        doc.model.follow("La🦢n", Follow::Whole);
        assert_eq!(doc.model.selection().unwrap().range(), 2..2);
    }
    let plan = "Plan\n\n- [[Oar crew]]\n\n";
    let rest = "## What happened\n\nWolves came.\n\n## Open threads\n\nAsk [[Oar crew]].\n";
    let mut doc = Doc::new(&format!("{plan}{rest}"));
    part_view(&mut doc);
    let at_heading = |doc: &Doc| doc.words.find("## What").unwrap();
    assert_eq!(
        doc.model.window().start().get(),
        plan.len(),
        "at rest: the part"
    );
    doc.model
        .set_selection(doc.model.caret(doc.words.find("Wolves").unwrap()));
    // The plan grows above the part: the caret stays on its words, the window on the heading.
    let words = doc.words.replacen("Plan\n", "Plan and Ash\n", 1);
    doc.own(&words, None);
    let caret = doc.model.selection().unwrap().head.get();
    assert_eq!(&doc.words[caret..caret + 6], "Wolves");
    assert_eq!(doc.model.window().start().get(), at_heading(&doc));
    // No move of the DM's reaches above the window.
    assert_eq!(doc.model.caret(0).head, doc.model.window().start());
    let all = doc.model.select(0..usize::MAX, false);
    assert_eq!(all.range(), at_heading(&doc)..doc.words.len());
    // One write that renames above and below the heading: the draft reads it line by line
    // (`changes_between`), one change on each renamed line, and the heading's line between
    // them is the same line. The window is where the heading is now, not past it.
    let renamed = doc.words.replace("Oar crew", "Reed crew");
    let at = doc.at;
    doc.own(&renamed, None);
    let changes = path(&doc.snapshot(), at, None).unwrap();
    assert_eq!(
        changes.len(),
        2,
        "one change for each renamed line: {changes:?}"
    );
    assert!(
        changes[0].0.at + changes[0].0.new < at_heading(&doc) && changes[1].0.at > at_heading(&doc),
        "neither change takes in the heading: {changes:?}"
    );
    // A write that changes every line of a long note: the line comparison stops at its limit
    // (it would cost the square of the lines), and the lines between the same first and last
    // line are one change.
    let long: Vec<String> = (0..3_000).map(|line| format!("Day {line}\n")).collect();
    let rewritten: Vec<String> = (0..3_000).map(|line| format!("Night {line}\n")).collect();
    let (long, rewritten): (Vec<&str>, Vec<&str>) = (
        long.iter().map(String::as_str).collect(),
        rewritten.iter().map(String::as_str).collect(),
    );
    assert_eq!(
        line_hunks(&long, &rewritten),
        LineHunks::OverLimit {
            old: 0..3_000,
            new: 0..3_000
        },
        "a rewrite of every line of a long note takes the limited comparison"
    );
    assert_eq!(
        doc.model.window().start().get(),
        at_heading(&doc),
        "the window is the heading after a write that changed both sides of it"
    );
    // The whole note deleted, then put back (a view at rest, as a closed panel): the window
    // is the heading again.
    part_view(&mut doc);
    let whole = doc.words.clone();
    doc.own("", None);
    assert_eq!(doc.model.window().start().get(), 0);
    doc.undo();
    assert_eq!(doc.words, whole);
    assert_eq!(
        doc.model.window().start().get(),
        at_heading(&doc),
        "the window is the heading again"
    );
    assert_eq!(doc.model.selection(), None, "nothing stated a selection");
    // Typing in the one heading: while it does not match, the window is the whole note, and
    // the letters land together; Undo puts the part back.
    let heading_at = at_heading(&doc);
    doc.model.set_selection(doc.model.caret(heading_at + 5));
    for letter in ["x", "y"] {
        let caret = doc.model.selection().unwrap().head.get();
        let seat = doc.model.seat().unwrap().start().get();
        edit_view(&mut doc, caret - seat, letter, false);
    }
    assert!(doc.words.contains("## Whxyat happened"), "{}", doc.words);
    assert_eq!(
        doc.model.window().start().get(),
        0,
        "no heading matches: the whole note"
    );
    let caret = doc.model.selection().unwrap().head.get();
    assert_eq!(caret, heading_at + 7, "the caret stays after its letters");
    doc.undo();
    assert!(doc.words.contains("## What happened"));
    assert_eq!(
        doc.model.window().start().get(),
        heading_at,
        "the part again"
    );
    // Two headings: the caret in the first, the window keeps it while the rule finds the second.
    let two = format!("{plan}## What happened\n\nA.\n\n## What happened\n\nB.\n");
    let mut doc = Doc::new(&two);
    part_view(&mut doc);
    doc.model.set_selection(doc.model.caret(plan.len() + 4));
    edit_view(&mut doc, 4, "q", false);
    assert!(doc.words.starts_with(&format!("{plan}## Wqhat")));
    assert_eq!(
        doc.model.window().start().get(),
        plan.len(),
        "the window keeps the caret's heading"
    );
    let caret = doc.model.selection().unwrap().head.get();
    assert_eq!(
        &doc.words[caret - 1..caret],
        "q",
        "the caret stays after its letter"
    );
    // No heading: the whole note.
    let mut none = Doc::new("Plan\n\nWords.\n");
    part_view(&mut none);
    assert_eq!(none.model.window().start().get(), 0);
    // A view behind the log takes the words whole: a selection it held has no meaning in them.
    // It becomes a caret at its old byte, clipped, and nothing more: a caret above the part
    // widens the window, one on the heading's line stays there. Select all is the part.
    let mut doc = Doc::new(&format!("{plan}{rest}"));
    part_view(&mut doc);
    doc.model.set_selection(doc.model.caret(doc.words.len()));
    let mut behind = doc.model.clone();
    let old = doc.at;
    for _ in 0..=LOG {
        let words = format!("x{}", doc.words);
        doc.own(&words, None);
    }
    assert_eq!(path(&doc.snapshot(), old, None), None);
    let snapshot = doc.snapshot();
    behind.set_selection(behind.caret(plan.len()));
    behind.follow(&snapshot.words, Follow::Whole);
    assert_eq!(
        behind.selection().unwrap().range(),
        plan.len()..plan.len(),
        "a caret above the part stays at its old byte"
    );
    assert!(
        behind.window().start().get() <= plan.len(),
        "the window widens to it"
    );
    let mut on_heading = behind.clone();
    let on = at_heading(&doc) + 7;
    on_heading.set_selection(on_heading.select(at_heading(&doc) + 3..on, false));
    on_heading.follow(&format!("{}x", snapshot.words), Follow::Whole);
    assert_eq!(
        on_heading.selection().unwrap().range(),
        on..on,
        "a caret on the heading's line stays at its old byte"
    );
    behind.set_selection(behind.caret(doc.words.len()));
    assert_eq!(behind.window().start().get(), at_heading(&doc));
    behind.set_selection(behind.select(0..usize::MAX, false));
    assert_eq!(
        behind.selection().unwrap().range(),
        at_heading(&doc)..doc.words.len()
    );
    assert!(!behind.widen(super::super::Toward::Start));
    // The old selection can be wholly below the new heading. No byte of it is
    // meaningful in the replacement words when the view has missed the log.
    let mut behind = doc.model.clone();
    let end = doc.words.len();
    behind.set_selection(behind.select(end - 12..end - 4, false));
    let caret = behind.selection().unwrap().head.get();
    let old = doc.at;
    for _ in 0..=LOG {
        doc.own(&format!("{}x", doc.words), None);
    }
    let snapshot = doc.snapshot();
    assert_eq!(path(&snapshot, old, None), None);
    behind.follow(&snapshot.words, Follow::Whole);
    assert_eq!(
        behind.selection().unwrap().range(),
        caret..caret,
        "words taken whole leave a caret at the old caret's byte"
    );
    // A section's view (a window with an end), and a step typed in another section of the note
    // (another view of it): Ctrl+Z from the section's view takes the step back, and the view
    // shows no change: its caret stays on its words, and its window stays the section.
    let mut doc = Doc::new(&format!("{plan}{rest}"));
    let threads = doc.words.find("Ask").unwrap();
    doc.model.set_selection(doc.model.caret(threads));
    edit_view(&mut doc, 0, "Then ", false);
    assert!(doc.words.contains("Then Ask"));
    let rule = crate::note_editor::PartRule::Bounded(std::rc::Rc::new(|words: &str| {
        let start = words.find("## What happened\n").map_or(0, |at| at + 17);
        start
            ..words[start..]
                .find("\n## ")
                .map_or(words.len(), |at| start + at + 1)
    }));
    doc.model = NoteModel::new(doc.words.clone()).with_part(rule);
    let wolves = doc.words.find("Wolves").unwrap();
    doc.model.set_selection(doc.model.caret(wolves));
    let window = doc.model.window();
    assert!(
        !window.holds(threads),
        "the other section is outside the window"
    );
    doc.undo();
    assert!(!doc.words.contains("Then "), "Ctrl+Z took the step back");
    assert_eq!(
        doc.model.selection().unwrap().range(),
        wolves..wolves,
        "the caret stays on the section's words"
    );
    assert_eq!(doc.model.window(), window, "the window shows no change");
    // Other words loaded under the section's caret (a reload with a long paragraph above the
    // section): the caret is clipped into the section as the words now give it, and the window
    // stays the section, so the next letter cannot land in that paragraph.
    let long = format!("{plan}{}\n\n{rest}", "Rain on the ford. ".repeat(20));
    doc.model.follow(&long, Follow::Whole);
    let section =
        long.find("## What happened\n").unwrap() + 17..long.find("\n## Open").unwrap() + 1;
    let caret = doc.model.selection().unwrap().range();
    assert!(
        section.start <= caret.start && caret.end <= section.end,
        "a reload's caret is clipped into the section: {caret:?} {section:?}"
    );
    assert!(
        !doc.model.window().holds(long.find("Rain").unwrap()),
        "the window stays the section"
    );
    // A section whose only line goes by an outside change (`## NPCs\nRook\n## Loot`, a sync
    // removes `Rook`): the part has no line, so its window is the one place before the next
    // heading, and the caret stands there with a seat of no bytes, never on the next heading.
    // The letter typed there is a new line of the section, before the next heading.
    let npcs = || {
        crate::note_editor::PartRule::Bounded(std::rc::Rc::new(|words: &str| {
            let start = words.find("## NPCs\n").map_or(words.len(), |at| at + 8);
            start
                ..words[start..]
                    .find("## ")
                    .map_or(words.len(), |at| start + at)
        }))
    };
    let mut doc = Doc::new("## NPCs\nRook\n## Loot\nGold\n");
    doc.model = NoteModel::new(doc.words.clone()).with_part(npcs());
    doc.model.set_selection(doc.model.caret(10));
    doc.reset("## NPCs\n## Loot\nGold\n");
    let window = doc.model.window();
    assert_eq!(
        (window.start().get(), window.end().get()),
        (8, 8),
        "its window is one place, with no block"
    );
    assert_eq!(
        doc.model.selection(),
        Some(doc.model.caret(8)),
        "the caret stands at that place"
    );
    assert_eq!(
        doc.model.view().map(|view| view.text),
        Some(""),
        "its seat holds no bytes: not the next heading"
    );
    let caret = SeatByte::new(1);
    doc.take(
        "x",
        ViewSelection {
            anchor: caret,
            head: caret,
        },
    );
    assert_eq!(
        doc.words, "## NPCs\nx\n## Loot\nGold\n",
        "the letter is a new line of the section"
    );
    let window = doc.model.window();
    assert_eq!(
        &doc.words[window.start().get()..window.end().get()],
        "x",
        "the window is the new line"
    );
    // A view at rest on a part with no line opens at its place, and so does a note that ends
    // on the heading's line: the letter comes after a line ending.
    let mut resting = NoteModel::new("## NPCs\n## Loot\n").with_part(npcs());
    resting.open();
    assert_eq!(
        resting.view().map(|view| view.text),
        Some(""),
        "a view opened on a part with no line takes no block"
    );
    let mut doc = Doc::new("## NPCs");
    doc.model = NoteModel::new(doc.words.clone()).with_part(npcs());
    doc.model.open();
    doc.take(
        "x",
        ViewSelection {
            anchor: caret,
            head: caret,
        },
    );
    assert_eq!(
        doc.words, "## NPCs\nx",
        "the letter is on a line of its own"
    );
    // The Notes panel: Undo of a step made on the page above the part puts back the selection
    // it states, and the panel shows from its block.
    let mut doc = Doc::new(&format!("{plan}{rest}"));
    doc.model.set_selection(doc.model.caret(0));
    edit_view(&mut doc, 0, "Then ", false);
    part_view(&mut doc);
    let wolves = doc.words.find("Wolves").unwrap();
    doc.model.set_selection(doc.model.caret(wolves));
    doc.undo();
    let caret = doc.model.selection().unwrap().range();
    assert!(
        caret.end < plan.len(),
        "the panel takes the selection Undo states: {caret:?}"
    );
    assert_eq!(
        doc.model.window().start().get(),
        0,
        "and shows from its block"
    );
}

#[test]
fn typing_undo_groups_follow_the_time_and_byte_limits() {
    // Each checkpoint counts the input commits present in an Undo snapshot.
    fn check(name: &str, commits: &[(u64, &str, Joining)], checkpoints: &[usize]) {
        let mut versions = Versions::new();
        let mut words = String::from("Quay");
        let mut expected = vec![words.clone()];
        let start = Instant::now();
        for &(ms, text, joining) in commits {
            let at = words.len();
            let edit = Edit::Replace {
                cell: false,
                range: at..at,
                text: text.into(),
                before: Selection::caret(at),
                after: Selection::caret(at + text.len()),
                joining,
            };
            let now = start + Duration::from_millis(ms);
            versions.edit_as(&mut words, versions.revision(), edit, false, now);
            expected.push(format!("{}{text}", expected.last().unwrap()));
            assert_eq!(&words, expected.last().unwrap(), "{name} after {ms} ms");
        }
        let (&last, undo) = checkpoints.split_last().unwrap();
        assert_eq!(last, commits.len());
        for &at in undo.iter().rev() {
            let step = versions
                .undo(&mut words)
                .unwrap_or_else(|| panic!("{name}: missing Undo"));
            assert_eq!(words, expected[at], "{name} Undo to commit {at}");
            assert_eq!(
                step.selection,
                Some(Selection::caret(expected[at].len())),
                "{name} Undo caret"
            );
        }
        assert!(versions.undo(&mut words).is_none(), "{name}: extra Undo");
        for &at in &checkpoints[1..] {
            let step = versions
                .redo(&mut words)
                .unwrap_or_else(|| panic!("{name}: missing Redo"));
            assert_eq!(words, expected[at], "{name} Redo to commit {at}");
            assert_eq!(
                step.selection,
                Some(Selection::caret(expected[at].len())),
                "{name} Redo caret"
            );
        }
        assert!(versions.redo(&mut words).is_none(), "{name}: extra Redo");
    }

    use Joining::{Continues, NewThought};
    check(
        "pause since the last key, with the new thought's leading breaks",
        &[
            (0, "\n\nM", NewThought),
            (900, "a", Continues),
            (1_800, "ra", Continues),
            (3_300, " waits", Continues),
            (5_900, " here", Continues),
        ],
        &[0, 3, 4, 5],
    );

    let before_word_break = "x".repeat(79);
    let at_word_break = "x".repeat(80);
    let one_below_cap = format!("{}x", "é".repeat(62));
    let at_cap = "é".repeat(63);
    let one_above_cap = format!("{at_cap}x");
    for (name, first, second, gap, joins) in [
        ("just below the pause", "a", "b", 1_499, true),
        ("at the pause", "a", "b", 1_500, false),
        ("above the pause", "a", "b", 1_501, false),
        (
            "space after 79 bytes",
            before_word_break.as_str(),
            " y",
            0,
            true,
        ),
        (
            "space after 80 bytes",
            at_word_break.as_str(),
            " y",
            0,
            false,
        ),
        (
            "no space after 80 bytes",
            at_word_break.as_str(),
            "y",
            0,
            true,
        ),
        (
            "127 joined UTF-8 bytes",
            one_below_cap.as_str(),
            "é",
            0,
            true,
        ),
        ("128 joined UTF-8 bytes", at_cap.as_str(), "é", 0, true),
        (
            "129 joined UTF-8 bytes",
            one_above_cap.as_str(),
            "é",
            0,
            false,
        ),
    ] {
        let checkpoints: &[_] = if joins { &[0, 2] } else { &[0, 1, 2] };
        check(
            name,
            &[(0, first, Continues), (gap, second, Continues)],
            checkpoints,
        );
    }
}

/// A paste with line endings that reached the draft's own write: the selection it states moves
/// through the shorter text, so the next letter lands after the pasted words.
#[test]
fn a_write_that_normalises_moves_its_selection() {
    let mut doc = Doc::new("Stray words");
    let pasted = "Fir\r\nAsh";
    let new = format!("{pasted}Stray words");
    doc.own(&new, Some((pasted.len()..pasted.len(), false)));
    assert_eq!(doc.words, "Fir\nAshStray words");
    doc.model.open();
    let caret = doc.model.selection().unwrap().head.get();
    assert_eq!(&doc.words[caret..], "Stray words");
    doc.take("Fir\nAshQStray words", {
        let at = SeatByte::new(caret + 1);
        ViewSelection {
            anchor: at,
            head: at,
        }
    });
    assert_eq!(doc.words, "Fir\nAshQStray words");
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 600,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// D1/E2: an edit that reaches the draft late is carried by the same map a view's selection
    /// takes. For any words, any selection, any change logged between: following the selection
    /// through the change and then replacing it, and carrying the replacement through the
    /// change, give the same words; and the history replays to them.
    #[test]
    fn a_carried_edit_lands_where_the_followed_selection_is(
        source in "[a-z \n]{0,24}",
        selected in (any::<usize>(), any::<usize>()),
        changed in (any::<usize>(), any::<usize>()),
        put in "[d-f ]{0,4}",
        text in "[x-z]{0,3}",
    ) {
        let pick = |words: &str, (a, b): (usize, usize)| {
            let (a, b) = (floor(words, a), floor(words, b));
            a.min(b)..a.max(b)
        };
        let start = Doc::new(&source);
        let selection = pick(&start.words, selected);
        let cut = pick(&start.words, changed);
        let changed_words = format!("{}{put}{}", &start.words[..cut.start], &start.words[cut.end..]);
        let replace = |range: Range<usize>| Edit::Replace {
            cell: false,
            range: range.clone(),
            text: text.clone(),
            before: Selection::of(range.clone(), false),
            after: Selection::of(range.start + text.len()..range.start + text.len(), false),
            joining: Joining::Continues,
        };
        // Followed: the view takes the change, then the DM replaces its selection.
        let mut followed = Doc::new(&source);
        let base = followed.at;
        followed.own(&changed_words, None);
        let kept = path(&followed.snapshot(), base, None).expect("the log reaches back")
            .iter()
            .fold(Selection::of(selection.clone(), false), |selection, (change, _)| change.kept(selection));
        let at = followed.versions.revision();
        followed.versions.edit(&mut followed.words, at, replace(kept.range()));
        // Carried: the replacement made on the old words reaches the draft after the change.
        let mut carried = Doc::new(&source);
        let base = carried.at;
        carried.own(&changed_words, None);
        let moved_on = carried.versions.revision() != base;
        let applied = carried.versions.edit(&mut carried.words, base, replace(selection.clone()));
        prop_assert_eq!(applied.carried, moved_on);
        prop_assert_eq!(&followed.words, &carried.words);
        prop_assert!(carried.versions.replays(&carried.words));
        // The find's replace is exact (`Exact::Replace`): it acts on the matches drawn on the
        // old words, so after a change it makes nothing; on the same words it is made.
        let mut exact = Doc::new(&source);
        let base = exact.at;
        exact.own(&changed_words, None);
        let before = exact.words.clone();
        let applied = exact.versions.edit(
            &mut exact.words,
            base,
            Edit::Exact(Exact::Replace {
                range: selection.clone(),
                text: text.clone(),
                before: Selection::of(selection.clone(), false),
            }),
        );
        prop_assert_eq!(applied.made, !moved_on);
        if moved_on {
            prop_assert_eq!(&exact.words, &before);
        } else {
            let replaced = format!("{}{text}{}", &before[..selection.start], &before[selection.end..]);
            prop_assert_eq!(&exact.words, &replaced);
        }
        prop_assert!(exact.versions.replays(&exact.words));
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 400,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// D1: an edit that reaches the draft late (its view's words are of an older revision) is
    /// never dropped: whatever the writes between its base and its arrival (the DM's edits from
    /// another view, own writes, acts and loads, Undo and Redo, more than the log keeps), its new
    /// text is in the words afterwards exactly once, and the history replays to the words.
    #[test]
    fn a_late_edit_lands_exactly_once(
        source in "[a-z \n]{0,30}",
        place in (any::<usize>(), any::<usize>()),
        writes in prop::collection::vec(write(), 0..80),
    ) {
        const MARK: &str = "⟦late⟧";
        let mut doc = Doc::new(&source);
        let base = doc.versions.revision();
        let (a, b) = (floor(&doc.words, place.0), floor(&doc.words, place.1));
        let (a, b) = (a.min(b), a.max(b));
        let caret = Selection::of(a..a, false);
        let late = Edit::Replace {
            cell: false,
            range: a..b,
            text: MARK.to_owned(),
            before: caret,
            after: Selection::of(a + MARK.len()..a + MARK.len(), false),
            joining: Joining::Continues,
        };
        for write in writes {
            match write {
                Write::Type(at, words) => edit_view(&mut doc, at, &words, false),
                Write::Delete(at) => edit_view(&mut doc, at, "", true),
                Write::Move(_) => {}
                Write::Own(at, words, caret) => {
                    let at = floor(&doc.words, at);
                    let new = format!("{}{words}{}", &doc.words[..at], &doc.words[at..]);
                    let end = at + words.len();
                    doc.own(&new, caret.then_some((end..end, false)));
                }
                Write::Reset(at) => {
                    let at = floor(&doc.words, at);
                    let new = doc.words[..at].to_owned();
                    doc.reset(&new);
                }
                Write::Undo => {
                    doc.undo();
                }
                Write::Redo => {
                    doc.redo();
                }
            }
        }
        let moved_on = base != doc.versions.revision();
        let applied = doc.versions.edit(&mut doc.words, base, late);
        prop_assert_eq!(applied.carried, moved_on);
        prop_assert_eq!(doc.words.matches(MARK).count(), 1, "in {:?}", doc.words);
        prop_assert!(doc.versions.replays(&doc.words));
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 400,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// For any words and any selection a view comes to (stated by a change, set, typed), the
    /// selection lies inside the window, the window starts a segment and ends one (or, for a
    /// section with no line, is one place at a segment's edge): a part that runs to the note's
    /// end (the Notes panel) and one that ends at the next heading (a section tile) alike.
    #[test]
    fn a_window_holds_its_selection(
        words in "[a#\n ü]{0,30}",
        stated in (any::<usize>(), any::<usize>()),
        typed in "[a#\n]{0,3}",
        set in (any::<usize>(), any::<usize>()),
        ends in any::<bool>(),
    ) {
        fn rule(words: &str) -> usize {
            words.find("\n#").map_or(0, |at| at + 1)
        }
        // A section: after the first heading line, to the line of the next one.
        fn section(words: &str) -> std::ops::Range<usize> {
            let start = words.find('\n').map_or(words.len(), |at| at + 1);
            let end = words[start..].find("\n#").map_or(words.len(), |at| start + at + 1);
            start..end
        }
        let holds = |model: &NoteModel| -> Result<(), TestCaseError> {
            let (window, end) = (model.window().start().get(), model.window().end().get());
            let place = window == end
                && model
                    .segments()
                    .iter()
                    .any(|segment| segment.text.start == window || segment.text.end == window);
            prop_assert!(place || model.segments().iter().any(|segment| segment.text.start == window));
            prop_assert!(place || model.segments().iter().any(|segment| segment.text.end == end));
            prop_assert!(window <= end, "{window} after {end}");
            if let Some(selection) = model.selection() {
                prop_assert!(selection.range().start >= window, "{selection:?} above {window}");
                prop_assert!(selection.range().end <= end, "{selection:?} below {end}");
                prop_assert!(model.seat().unwrap().start().get() >= window);
                prop_assert!(model.seat().unwrap().end().get() <= end);
            }
            Ok(())
        };
        let mut doc = Doc::new(&words);
        let part: crate::note_editor::PartRule = if ends {
            crate::note_editor::PartRule::Bounded(std::rc::Rc::new(section))
        } else {
            crate::note_editor::PartRule::ToTheEnd(rule)
        };
        doc.model = doc.model.with_part(part);
        holds(&doc.model)?;
        let len = doc.words.len();
        let selection = Selection::of(stated.0 % (len + 1)..stated.1 % (len + 1), false);
        let placed = Placement { selection, cell: false };
        doc.model.follow(&doc.words, Follow::Changes(&[(Change { at: 0, old: 0, new: 0 }, Some(placed))]));
        holds(&doc.model)?;
        let caret = doc.model.selection().unwrap().head.get();
        let seat = doc.model.seat().unwrap().start().get();
        edit_view(&mut doc, caret - seat, &typed, typed.is_empty());
        holds(&doc.model)?;
        doc.model.set_selection(doc.model.select(set.0..set.1, false));
        holds(&doc.model)?;
    }
}
