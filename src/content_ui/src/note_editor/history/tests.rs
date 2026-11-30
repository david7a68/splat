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
    let changes = path(&snapshot, at).expect("the log reaches the old revision");
    assert_eq!(changes.len(), 2);
    other.follow(&snapshot.words, Follow::Changes(&changes), 0);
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
        range: 0..3,
        text: "Elm".into(),
        before: selection,
        after: selection,
        joining: Joining::Continues,
    };
    let applied = doc.versions.edit(&mut doc.words, at, edit);
    assert!(applied.carried);
    assert_eq!(doc.words, "Ash oldElm road\n\nBirch grove\nCedar.\n");
    // A sync inserts words immediately before a selected word. Whether its new frame
    // arrived before the typing or just after it, the same selected letters are replaced.
    let mut suffix = Doc::new("The reed.");
    let base = suffix.at;
    let selection = Selection::of(4..8, false);
    let synced = "The tall reed.";
    suffix.reset(synced);
    let (change, _) = path(&suffix.snapshot(), base).unwrap()[0];
    assert_eq!(&synced[change.kept(selection).range()], "reed");
    suffix.versions.edit(
        &mut suffix.words,
        base,
        Edit::Replace {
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
    // Further behind than the log: no way, so the words come whole.
    let old = doc.at;
    for _ in 0..=LOG {
        let words = format!("{}x", doc.words);
        doc.own(&words, None);
    }
    assert_eq!(path(&doc.snapshot(), old), None);
}

/// The Notes panel's window on the note: the draft keeps the part's start (`Snapshot::part`), set
/// by a load and moved by every change as it is made; a view takes it at each follow and keeps no
/// window of its own. A write above the part moves the part with the words, not the selection's
/// meaning; words put in exactly at the start are the part's; the caret never goes above it; a
/// view too far behind takes the words whole and the part with them.
#[test]
fn a_window_follows_the_words_and_holds_the_caret() {
    let part = |words: &str| words.find("## What").unwrap_or(0);
    let mut doc = Doc::new("");
    doc.versions.loaded(
        &mut doc.words,
        "Plan\n## What happened\nWolves came.\n",
        part,
    );
    let start = doc.words.find("## What").unwrap();
    assert_eq!(doc.snapshot().part, start, "a load sets the part");
    let old = doc.words.clone();
    let mut view = NoteModel::new(doc.words.clone());
    view.follow(&doc.words, Follow::Whole, doc.snapshot().part);
    assert_eq!(view.window().get(), start);
    view.set_selection(view.caret(doc.words.find("Wolves").unwrap()));
    let follow = |view: &mut NoteModel, doc: &mut Doc, words: &str| {
        let at = doc.versions.revision();
        doc.own(words, None);
        let snapshot = doc.snapshot();
        let changes = path(&snapshot, at).expect("the log reaches back");
        view.follow(&snapshot.words, Follow::Changes(&changes), snapshot.part);
        snapshot.part
    };
    // The plan grows above the part.
    let words = doc.words.replacen("Plan\n", "Plan and Ash\n", 1);
    let moved = follow(&mut view, &mut doc, &words);
    assert_eq!(
        moved,
        doc.words.find("## What").unwrap(),
        "the part moves with the words"
    );
    let caret = view.selection().unwrap().head.get();
    assert_eq!(
        &view.source()[caret..caret + 6],
        "Wolves",
        "the caret stays on its words"
    );
    assert_eq!(view.window().get(), moved);
    // No byte above the window: a caret there is clipped to its start.
    assert_eq!(view.caret(0).head, view.window());
    // Words put in exactly at the part's start are the part's.
    let words = format!("{}Fen. {}", &doc.words[..moved], &doc.words[moved..]);
    assert_eq!(follow(&mut view, &mut doc, &words), moved);
    // A change across the part's start: the selection stays on its words.
    let words = doc.words.replacen("Ash\nFen. ## What", "Ash ## When", 1);
    follow(&mut view, &mut doc, &words);
    let caret = view.selection().unwrap().head.get();
    assert_eq!(&view.source()[caret..caret + 6], "Wolves");
    // A view behind the log takes the words whole, and the part with them.
    let mut behind = NoteModel::new(old);
    behind.set_selection(behind.caret(0));
    let snapshot = doc.snapshot();
    behind.follow(&snapshot.words, Follow::Whole, snapshot.part);
    behind.set_selection(behind.select(0..usize::MAX, false));
    assert_eq!(
        behind.selection().unwrap().range().start,
        behind.window().get()
    );
    assert_eq!(
        behind.window().get(),
        behind.window_for(snapshot.part).get()
    );
    let mut blank = NoteModel::new("Old plan.\n\n## New\n");
    for start in [10, blank.source().len(), 0] {
        let words = blank.source().to_owned();
        blank.follow(&words, Follow::Whole, start);
        blank.set_selection(blank.select(0..usize::MAX, true));
        assert_eq!(
            blank.selection().unwrap().range(),
            start..blank.source().len()
        );
        assert_eq!(blank.seat().unwrap().start().get(), start);
        assert!(!blank.widen(super::super::Toward::Start));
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
        let kept = path(&followed.snapshot(), base).expect("the log reaches back")
            .iter()
            .fold(Selection::of(selection.clone(), false), |selection, (change, _)| change.kept(selection));
        let at = followed.versions.revision();
        followed.versions.edit(&mut followed.words, at, replace(kept.range()));
        // Carried: the replacement made on the old words reaches the draft after the change.
        let mut carried = Doc::new(&source);
        let base = carried.at;
        carried.own(&changed_words, None);
        let moved_on = carried.versions.revision() != base;
        let applied = carried.versions.edit(&mut carried.words, base, replace(selection));
        prop_assert_eq!(applied.carried, moved_on);
        prop_assert_eq!(&followed.words, &carried.words);
        prop_assert!(carried.versions.replays(&carried.words));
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
