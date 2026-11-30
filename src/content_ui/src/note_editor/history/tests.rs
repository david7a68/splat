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
            prop_assert_eq!(doc.at, doc.versions.revision());
        }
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
    let changes = path(&snapshot, at, 0, 0, None).expect("the log reaches the old revision");
    assert_eq!(changes.len(), 2);
    other.follow(&snapshot.words, Follow::Changes(&changes));
    let selection = other.selection().unwrap();
    assert_eq!(
        &other.source()[selection.range()],
        "Birch",
        "the same words"
    );
    assert!(selection.reversed(), "and the same direction");
    // An edit made at the old revision is carried to its place now. The page's typing changed
    // the bytes it replaced ("Ash" lies in that change), so they stay, and its new text goes in
    // once, at its carried place.
    let edit = Edit {
        at: 0,
        old: "Ash".into(),
        new: "Elm".into(),
        before: selection,
        after: selection,
        joining: Joining::Continues,
    };
    let applied = doc.versions.edit(&mut doc.words, at, edit);
    assert!(applied.carried);
    assert_eq!(doc.words, "ElmAsh old road\n\nBirch grove\nCedar.\n");
    // Y6: a step (Ctrl+Z) states its selection only to the view that asked for it; another
    // view's selection moves with the bytes the step changed, and stays on its words.
    let before = doc.versions.revision();
    let mut other = NoteModel::new(doc.words.clone());
    let birch = doc.words.find("Birch").unwrap();
    other.set_selection(other.select(birch..birch + 5, false));
    assert!(doc.undo());
    let snapshot = doc.snapshot();
    let asked = path(&snapshot, before, 0, 0, Some(snapshot.revision)).unwrap();
    assert!(
        asked.iter().any(|(_, stated)| stated.is_some()),
        "Y6: the asking view takes the step's selection"
    );
    let changes = path(&snapshot, before, 0, 0, None).unwrap();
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
    // Further behind than the log: no way, so the words come whole.
    let old = doc.at;
    for _ in 0..=LOG {
        let words = format!("{}x", doc.words);
        doc.own(&words, None);
    }
    assert_eq!(path(&doc.snapshot(), old, 0, 0, None), None);
}

/// The Notes panel's part starts `offset` bytes in: a change before it moves the part, one in it
/// moves the selection, one across its start has no way.
#[test]
fn a_part_follows_by_its_offset() {
    let mut doc = Doc::new("Plan\n## What happened\nWolves came.\n");
    let start = doc.words.find("## What").unwrap();
    let at = doc.at;
    let wolves = doc.words.find("Wolves").unwrap() - start;
    let mut part = NoteModel::new(doc.words[start..].to_owned());
    part.set_selection(part.caret(wolves));
    // The plan grows above the part.
    let words = doc.words.replacen("Plan\n", "Plan and Ash\n", 1);
    doc.own(&words, None);
    let snapshot = doc.snapshot();
    let new_start = snapshot.words.find("## What").unwrap();
    let changes =
        path(&snapshot, at, start, new_start, None).expect("a change above moves the part");
    part.follow(&snapshot.words[new_start..], Follow::Changes(&changes));
    let caret = part.selection().unwrap().head.get();
    assert_eq!(
        &part.source()[caret..caret + 6],
        "Wolves",
        "the caret stays on its words"
    );
    assert_eq!(
        path(&snapshot, at, start, start, None),
        None,
        "a part that ends elsewhere"
    );
    // A change across the part's start.
    let at = doc.at;
    let words = doc.words.replacen("Ash\n## What", "Ash ## When", 1);
    doc.own(&words, None);
    assert_eq!(path(&doc.snapshot(), at, new_start, 0, None), None);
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
    let taken = doc.take("Fir\nAshQStray words", {
        let at = SeatByte::new(caret + 1);
        ViewSelection {
            anchor: at,
            head: at,
        }
    });
    assert!(matches!(taken, Taken::Edited(_)));
    assert_eq!(doc.words, "Fir\nAshQStray words");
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
        let late = Edit {
            at: a,
            old: doc.words[a..b].to_owned(),
            new: MARK.to_owned(),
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
