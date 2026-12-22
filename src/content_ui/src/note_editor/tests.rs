use super::history::{BodyRevision, path};
use super::markdown_keys::{
    MarkdownKey,
    tests::samples::{boundary, note},
};
use super::*;
use crate::note_draft::NoteBody;
use proptest::prelude::*;

/// The draft and one view of it, joined as the kit joins them.
pub(super) struct Doc {
    pub words: NoteBody,
    pub model: NoteModel,
    pub at: BodyRevision,
}

impl Doc {
    pub fn new(source: &str) -> Self {
        let words = NoteBody::new(source);
        Self {
            model: NoteModel::new(words.to_string()),
            at: words.revision(),
            words,
        }
    }

    /// The draft takes the model's edit.
    pub fn hand(&mut self, edit: Edit) {
        self.at = self.words.edit(self.at, edit).revision;
        assert_eq!(self.words.as_str(), self.model.source());
    }

    /// Replace bytes of the displayed text, as a key or a paste does.
    pub fn put(&mut self, range: Range<usize>, words: &str) {
        let (old, seat) = (self.words.to_string(), self.model.seat().unwrap().range());
        let mut text = self.model.display().unwrap().text.to_owned();
        text.replace_range(range.clone(), words);
        let caret = Selection::caret(range.start + words.len());
        if let Taken::Edited(edit) = self.model.take_display(&text, caret, Some(range)) {
            self.hand(edit);
        }
        self.model.settle();
        let new = self.words.as_str();
        assert!(new.starts_with(&old[..seat.start]) && new.ends_with(&old[seat.end..]));
    }

    pub fn type_words(&mut self, words: &str) {
        self.put(self.model.display().unwrap().selection.range(), words);
    }

    pub fn follow(&mut self) {
        let snapshot = self.words.snapshot();
        match path(&snapshot, self.at, Some(snapshot.revision)) {
            Some(changes) => {
                self.model
                    .follow(&snapshot.words, Follow::Changes(&changes));
            }
            None => self.model.follow(&snapshot.words, Follow::Whole),
        }
        self.at = snapshot.revision;
    }

    pub fn step(&mut self, undo: bool) -> bool {
        let done = self.words.step(undo);
        self.follow();
        done
    }

    fn shown(&self) -> &str {
        self.model.display().unwrap().text
    }
}

fn select(range: Range<usize>, reversed: bool) -> Selection {
    Selection::of(range, reversed)
}

/// A Splat data call-out or a Splat comment, as World manages them.
fn managed(block: &str) -> Option<String> {
    ["> [!note]- Splat data", "<!-- splat:"]
        .iter()
        .any(|start| block.starts_with(start))
        .then(|| "Splat data".to_owned())
}

#[test]
fn each_block_and_blank_run_is_one_segment() {
    use BlockKind::*;
    for (source, expected) in [
        (
            "\n\n# Title\n\nWords on\ntwo lines.\n\n\n- a\n- [ ] b\n  more of b\n  - c\n- loose\n\n  second\n\n> q\n> r\n>\n> s",
            &[
                ("\n", Blank),
                ("# Title", Heading(1)),
                ("", Blank),
                ("Words on\ntwo lines.", Paragraph),
                ("\n", Blank),
                ("- a", Item),
                ("- [ ] b\n  more of b", Item),
                ("  - c", Item),
                ("- loose", Item),
                ("", Blank),
                ("  second", Paragraph),
                ("", Blank),
                ("> q\n> r", Paragraph),
                (">", Blank),
                ("> s", Paragraph),
            ][..],
        ),
        (
            "| a |\n| - |\n| 1 |\n```\ncode\n\nmore\n```\n---\n<!-- note -->\nlast\n",
            &[
                ("| a |\n| - |\n| 1 |", Table),
                ("```\ncode\n\nmore\n```", Code),
                ("---", Rule),
                ("<!-- note -->", Html),
                ("last", Paragraph),
                ("", Blank),
            ],
        ),
        (
            "Words.\n\n> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14\n\n> Quote.\n\n<!-- splat:rolls d20 -->\nlast",
            &[
                ("Words.", Paragraph),
                ("", Blank),
                ("> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14", Managed),
                ("", Blank),
                ("> Quote.", Paragraph),
                ("", Blank),
                ("<!-- splat:rolls d20 -->", Managed),
                ("last", Paragraph),
            ],
        ),
        // A line of quote marks is blank only in a quote and in no other block.
        (
            "Lazy\n    >\n\n    >\n    x\n\n> > a\n> >\n> > b",
            &[
                ("Lazy\n    >", Paragraph),
                ("", Blank),
                ("    >\n    x", Code),
                ("", Blank),
                ("> > a", Paragraph),
                ("> >", Blank),
                ("> > b", Paragraph),
            ],
        ),
        (
            "- Alder\n      >\n  reed\n- Fir\n\n>\n> Ash",
            &[
                ("- Alder\n      >\n  reed", Item),
                ("- Fir", Item),
                ("\n>", Blank),
                ("> Ash", Paragraph),
            ],
        ),
        ("", &[("", Blank)]),
    ] {
        let found = segments_with(source, Some(managed));
        let found: Vec<_> = found
            .iter()
            .map(|segment| (&source[segment.text.clone()], segment.kind))
            .collect();
        assert_eq!(found, expected);
    }
    // An empty item keeps its mark. An item that starts with another block opens as source.
    let source = "-\n- # h\n- > q\n- \\*x\n- [ ]\n- - a\n> - q\n1.  one\n- [x] \n- a\n\t- tab\n- ";
    let marks: Vec<_> = segments(source)
        .iter()
        .map(|segment| segment.mark.clone().map_or("", |mark| &source[mark]))
        .collect();
    assert_eq!(
        marks,
        [
            "-", "", "", "", "- [ ]", "", "- ", "1.  ", "- [x] ", "- ", "- ", "- "
        ]
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..ProptestConfig::default() })]

    /// The segments give the source again, and a selection opens the ones it touches.
    #[test]
    fn segments_cover_the_source(source in note(), a in any::<usize>(), b in any::<usize>()) {
        let segments = segments(&source);
        let texts: Vec<_> = segments.iter().map(|segment| &source[segment.text.clone()]).collect();
        prop_assert_eq!(texts.join("\n"), source.as_str());
        let mut model = NoteModel::new(source.clone());
        model.toggle_source();
        model.set_selection(select(boundary(&source, a)..boundary(&source, b), false));
        let range = model.selection().unwrap().range();
        let held: Vec<_> = segments
            .iter()
            .filter(|segment| segment.text.start <= range.end && range.start <= segment.text.end)
            .collect();
        let words = held[0].words_start();
        let start = if range.start < words { held[0].text.start } else { words };
        prop_assert_eq!(model.seat().unwrap().range(), start..held.last().unwrap().text.end);
    }

    /// Any moves, edits and writes, with any numbers: the view caches the draft, its selection
    /// is a place in the words, and Undo goes back to the first words through states that the DM
    /// saw. No `\r` gets in.
    #[test]
    fn any_steps_keep_the_words_and_undo_them(
        source in note(),
        literal in any::<bool>(),
        steps in prop::collection::vec((0..9usize, any::<usize>(), any::<usize>(), any::<bool>()), 1..30),
    ) {
        let mut doc = Doc::new(&source);
        if literal {
            doc.model.toggle_source();
        }
        let mut first = doc.words.to_string();
        let mut seen = vec![first.clone()];
        for (kind, a, b, flag) in steps {
            let words = doc.words.to_string();
            let kept = doc.model.stamp(());
            let (a, b) = if flag { (a % (words.len() + 2), b % (words.len() + 2)) } else { (a, b) };
            match kind {
                0 => doc.model.set_selection(doc.model.caret(a)),
                1 => doc.model.set_selection(doc.model.select(a..b, flag)),
                2 => {
                    if let Some(edit) = doc.model.toggle_task(NoteByte(a)) {
                        doc.hand(edit);
                    }
                }
                3 | 4 => {
                    if let Some(view) = doc.model.display() {
                        let (a, b) = (boundary(view.text, a), boundary(view.text, b));
                        let put = ["x", "", "x\r\ny\rz", "**", "\n"][b % 5];
                        doc.put(a.min(b)..a.max(b), put);
                    }
                }
                5 | 6 => {
                    doc.step(kind == 5);
                    prop_assert!(seen.contains(&doc.words.to_string()), "a step gives words the DM saw");
                }
                7 => {
                    doc.model.widen(if flag { Toward::Start } else { Toward::End });
                    doc.model.settle();
                }
                _ => {
                    doc.words.act(&words[..boundary(&words, a)]);
                    doc.follow();
                    (first, seen) = (doc.words.to_string(), Vec::new());
                }
            }
            prop_assert_eq!(doc.words.as_str(), doc.model.source());
            seen.push(doc.words.to_string());
            let text = doc.model.source();
            prop_assert!(!text.contains('\r'));
            if let Some(selection) = doc.model.selection() {
                let own = doc.model.select(selection.anchor.0..selection.head.0, false);
                prop_assert_eq!(own.range(), selection.range(), "a place in the words");
            }
            prop_assert!(doc.model.read(&kept).is_none() || text == words);
        }
        while doc.step(true) {}
        prop_assert_eq!(doc.words.as_str(), first);
    }
}

#[test]
fn typing_joins_until_the_dm_moves_or_starts_a_line() {
    let mut doc = Doc::new("Road.\n\nWolves.\n");
    doc.model.set_selection(Selection::caret(4));
    let steps = |doc: &Doc| doc.words.steps().0;
    for key in ["a", "b", "c"] {
        doc.type_words(key);
    }
    assert_eq!(steps(&doc), 1);
    doc.model.set_selection(Selection::caret(7));
    for key in ["d", "\n", "e", "f"] {
        doc.type_words(key);
    }
    assert_eq!(steps(&doc), 4);
    doc.put(10..11, "");
    doc.put(9..10, "");
    assert_eq!(steps(&doc), 5, "deletes that go on join");
    doc.type_words("g");
    assert_eq!(doc.words.as_str(), "Roadabcd\ng.\n\nWolves.\n");
    assert!(doc.step(true) && doc.step(true));
    assert_eq!(doc.words.as_str(), "Roadabcd\nef.\n\nWolves.\n");
    assert!(doc.step(false));
    doc.type_words("h");
    assert!(!doc.step(false), "a new edit ends Redo");

    // A formatting key waits for the words, which are one step with their marks.
    let before = (doc.words.to_string(), doc.model.selection());
    assert!(
        doc.model
            .markdown_key(MarkdownKey::Strong, |_, _| true)
            .is_none()
    );
    for key in ["F", "é", "e"] {
        doc.type_words(key);
    }
    assert_eq!(doc.words.as_str(), before.0.replace("h.", "h**Fée**."));
    assert!(doc.step(true));
    assert_eq!((doc.words.to_string(), doc.model.selection()), before);

    // Long typing breaks between words, and a paste is a step of its own.
    let mut doc = Doc::new("Old");
    doc.model.set_selection(select(0..3, true));
    let first = "Mara found the missing silver key in the flour sack by the old quay. Jon took the";
    for letter in first.chars().chain(" ferry".chars()) {
        doc.type_words(letter.encode_utf8(&mut [0; 4]));
    }
    doc.type_words(&"雪".repeat(100));
    assert!(doc.step(true) && doc.step(true));
    assert_eq!(doc.words.as_str(), first);
    assert!(doc.step(true));
    assert_eq!(doc.words.as_str(), "Old");
    assert_eq!(doc.model.selection(), Some(select(0..3, true)));

    // The first key after a bare list mark puts in its blank.
    let mut doc = Doc::new("-");
    doc.model.set_typing_caret(NoteByte(1));
    doc.type_words("Key");
    assert_eq!(doc.words.as_str(), "- Key");
}

/// Replace `word` where it stands in `source`, and give the new words with the counts kept.
fn replaced(source: &str, literal: bool, word: &str, with: &str) -> (String, usize, usize) {
    let mut doc = Doc::new(source);
    doc.model.set_selection(select(0..source.len(), false));
    if literal {
        doc.model.toggle_source();
    }
    let hits: Vec<_> = source
        .match_indices(word)
        .map(|(at, _)| at..at + word.len())
        .collect();
    let edits = doc.model.replace_matches(&hits, with, |_, _| true);
    if let Some((edit, _)) = edits.made {
        doc.hand(edit);
        assert_eq!(doc.words.steps(), (1, 0));
        let new = doc.words.to_string();
        assert!(doc.step(true) && doc.words.as_str() == source && doc.step(false));
        return (new, edits.kept_cells, edits.kept_links);
    }
    (source.to_owned(), edits.kept_cells, edits.kept_links)
}

#[test]
fn replace_keeps_destinations_cells_and_marks() {
    let links =
        "[[Gate]] [Gate][] [Gate](path) ![[Gate|Gate]] <https://Gate.org> Gate\n\n[Gate]: Gate.md";
    let kept =
        "[[Gate]] [Gate][] [Door](path) ![[Gate|Door]] <https://Gate.org> Door\n\n[Gate]: Gate.md";
    assert_eq!(replaced(links, false, "Gate", "Door").0, kept);
    let unlabelled = "[](/Jon) ![](Jon.png) <Jon@example.org>";
    for (source, literal, word, with, new) in [
        ("[Gate](path)", false, "Gate", "A]", "[Gate](path)"),
        ("[Gate](path) on", false, "Gate", "", " on"),
        (unlabelled, false, "Jon", "Sam", unlabelled),
        (
            unlabelled,
            true,
            "Jon",
            "Sam",
            "[](/Sam) ![](Sam.png) <Sam@example.org>",
        ),
        (
            "The **last boat** left",
            false,
            "last ",
            "",
            "The **boat** left",
        ),
        (
            "The **last boat** left",
            false,
            "last",
            "",
            "The **last boat** left",
        ),
        (
            "The **last boat** left",
            false,
            "last boat",
            "*",
            "The **last boat** left",
        ),
        (
            "The ***last boat*** left",
            false,
            "last boat",
            "",
            "The  left",
        ),
        ("**MaraMara**", false, "Mara", "", ""),
        ("[Mara](Mara.md)", true, "Mara", "", "[](.md)"),
    ] {
        assert_eq!(replaced(source, literal, word, with).0, new);
    }
    let table = "[[Ford|Mara]]\n\n| Name | Promise |\n| --- | --- |\n| Mara | [Mara](Mara.md) |";
    let alias = table.replacen("Mara", "Mara|Mist", 1);
    assert_eq!(replaced(table, false, "Mara", "Mara|Mist"), (alias, 2, 1));
    // Without a leading bar, a word can make the row another block.
    let plain = "Count|Promise\n---|---\nFive|Return the key";
    for with in ["", "Five\\", "> 5"] {
        assert_eq!(replaced(plain, false, "Five", with), (plain.into(), 1, 0));
    }
    // A section's Replace stays in the section.
    let body = "Jon above.\n\nStart here.\n\n[Boat](Jon.md)\n\nBelow Jon.";
    let mut section =
        NoteModel::new(body).with_part(PartRule::Bounded(std::rc::Rc::new(|words| {
            words.find("Start").unwrap()..words.find("\nBelow").unwrap()
        })));
    section.toggle_source();
    let hits: Vec<_> = body
        .match_indices("Jon")
        .map(|(at, _)| at..at + 3)
        .collect();
    section.replace_matches(&hits, "Sam", |_, _| true);
    assert_eq!(section.source(), body.replace("Jon.md", "Sam.md"));
}

#[test]
fn undo_comes_back_to_the_cell() {
    let source = "Mara\n\n| Name | Promise |\n| --- | --- |\n| Mara | [Mara](port.md) |";
    let hits: Vec<_> = source
        .match_indices("Mara")
        .map(|(at, _)| at..at + 4)
        .collect();
    let mut doc = Doc::new(source);
    let cell = doc.model.table_at(hits[1].start).unwrap().cell(1, 0);
    assert!(doc.model.open_cell(cell, hits[1].end));
    doc.type_words("!");
    let pick = doc
        .model
        .pick(hits[1].clone(), "[Mara](ford.md)", LinkEdit::Insert);
    doc.hand(pick.unwrap());
    let (edit, _) = doc
        .model
        .replace_matches(&hits[..1], "Rowan", |_, _| true)
        .made
        .unwrap();
    doc.hand(edit);
    for step in 0..3 {
        doc.model.set_selection(Selection::caret(0));
        assert!(doc.step(true));
        assert_eq!(doc.model.active_cell(), Some(cell), "step {step}");
    }
    assert_eq!(doc.words.as_str(), source);
    doc.model.set_selection(Selection::caret(0));
    assert!(doc.step(false));
    assert_eq!(doc.shown(), "Mara!");
    // A table open as source stays so.
    doc.model.table_source();
    let moved = hits[2].start + 1..hits[2].end + 1;
    let (edit, _) = doc
        .model
        .replace_matches(&[moved], "Rowan", |_, _| true)
        .made
        .unwrap();
    doc.hand(edit);
    assert_eq!(doc.model.active_cell(), None);
    assert!(doc.step(true));
    assert_eq!(doc.model.active_cell(), None);
}

#[test]
fn the_seat_widens_and_settles() {
    let source = "One.\n\nTwo.\n- [ ] Feed\n";
    let mut model = NoteModel::new(source);
    assert!(!model.widen(Toward::Start), "nothing is open");
    model.open();
    assert!(model.widen(Toward::End));
    assert_eq!(model.view().unwrap().text, "One.\n");
    model.settle();
    assert!(model.widen_to_words(Toward::End));
    assert_eq!(model.view().unwrap().text, "One.\n\nTwo.");
    assert!(!model.widen(Toward::Start));
    // An item opens at its words, and widens by its mark first.
    let feed = source.find("Feed").unwrap();
    model.set_selection(Selection::caret(feed));
    assert_eq!(model.view().unwrap().text, "Feed");
    assert_eq!(model.seat_kind(), Some(BlockKind::Item));
    assert!(model.widen_by_mark() && !model.widen_by_mark());
    assert_eq!(model.view().unwrap().text, "- [ ] Feed");
    assert!(model.widen(Toward::Start));
    assert_eq!(model.view().unwrap().text, "Two.\n- [ ] Feed");
    model.settle();
    assert_eq!(model.view().unwrap().text, "Feed");
}

#[test]
fn a_note_at_rest_opens_only_for_the_dm() {
    let mut doc = Doc::new("# Road\n\nWolves.\n");
    let taken = doc.model.take_display("x", Selection::caret(1), None);
    assert_eq!(taken, Taken::Same);
    doc.words.own_words("# Road\n\nWolves at dusk.\n", None);
    doc.follow();
    assert!(doc.step(true));
    assert_eq!(doc.model.selection(), None);
    doc.words.own_words("# Road\n\nAlder", Some((9..9, false)));
    doc.follow();
    assert_eq!(doc.shown(), "Alder", "a write can place the caret");
    // An input method can report the whole text.
    let mut model = NoteModel::new("[ford](gate.md) x");
    model.set_selection(Selection::caret(17));
    model.take_display("ford xy", Selection::caret(7), Some(0..6));
    assert_eq!(model.source(), "[ford](gate.md) xy");
}

#[test]
fn a_task_box_changes_one_byte() {
    let source = "- [ ] Feed the horses\n- [X] Pay the toll\n\nNot [ ] a task.\n";
    let mut doc = Doc::new(source);
    let boxes = ["[ ]", "[X]", "[ ] a"].map(|mark| NoteByte(source.find(mark).unwrap()));
    for at in &boxes[..2] {
        let edit = doc.model.toggle_task(*at).unwrap();
        doc.hand(edit);
    }
    assert!(doc.model.toggle_task(boxes[2]).is_none());
    let new = source.replacen("[ ]", "[x]", 1).replace("[X]", "[ ]");
    assert_eq!(doc.words.as_str(), new);
    assert!(doc.step(true) && doc.step(true));
    assert_eq!(doc.words.as_str(), source);
    // A press made on older words can mean another item's box.
    let press = doc.model.toggle_task(boxes[0]).unwrap();
    doc.words.act("- [ ] Birch");
    doc.words.edit(doc.at, press);
    assert_eq!(doc.words.as_str(), "- [ ] Birch");
}

/// A write moves the selection with its words. One that the write cuts becomes a caret.
#[test]
fn a_selection_follows_a_write() {
    let old = "The scout reached the red tower at noon.\n";
    for (words, now) in [("reached", "reached"), ("ower at noon", "")] {
        let mut doc = Doc::new(old);
        let at = old.find(words).unwrap();
        doc.model.set_selection(select(at..at + words.len(), true));
        let new = old.replace("scout", "guard").replace("red tower", "mill");
        doc.words.own_words(&new, None);
        doc.follow();
        let selection = doc.model.selection().unwrap();
        assert_eq!(&new[selection.range()], now);
        assert_eq!(selection.reversed(), !now.is_empty());
    }
}

#[test]
fn a_hold_keeps_the_seat_until_it_ends() {
    let source = "One two.\n\nThree four.\n\nFive [the ford](ford.md) now.\n";
    let at = |words: &str| source.find(words).unwrap();
    let (three, five) = (at("Three"), at("Five"));
    let mut model = NoteModel::new(source);
    model.set_selection(Selection::caret(4));
    let seat = model.seat();
    model.hold(NoteByte(4), NoteByte(five + 2));
    assert_eq!((model.holding(), model.seat()), (true, seat));
    let drawn = model.drawn_selection();
    assert_eq!((drawn.len(), &drawn[0]), (1, &(8..five + 2)));
    let part = select(4..8, false);
    assert_eq!(model.take_display("One two.", part, None), Taken::Same);
    let moved = model.take_display("One two.", Selection::caret(2), None);
    assert_eq!((moved, model.holding()), (Taken::Moved, false));
    // A hold above and below the seat.
    model.set_selection(Selection::caret(three + 1));
    model.hold(NoteByte(five + 1), NoteByte(1));
    assert_eq!(model.drawn_selection(), [1..three, three + 11..five + 1]);
    model.end_hold(None);
    assert_eq!(model.selection(), Some(select(1..five + 1, true)));
    // In the open block a hold keeps its exact bytes.
    let label = at("the ford") + 2;
    model.set_selection(Selection::caret(five));
    model.hold(NoteByte(label), NoteByte(five));
    model.end_hold(None);
    assert_eq!(model.selection(), Some(select(five..label, true)));
    // At rest a hold has no seat. It takes a link whole, but in Source its exact bytes.
    for (literal, range) in [
        (false, at("[the")..at(" now")),
        (true, at("the")..at(" now")),
    ] {
        let mut model = NoteModel::new(source);
        if literal {
            model.toggle_source();
        }
        model.hold(NoteByte(at(" now")), NoteByte(at("the")));
        assert_eq!(model.seat(), None);
        model.end_hold(None);
        assert_eq!(model.selection(), Some(select(range, true)));
    }
}
