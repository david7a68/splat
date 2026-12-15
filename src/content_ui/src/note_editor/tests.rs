use super::history::{BodyRevision, Snapshot, Versions};
use super::markdown_keys::samples::{boundary, note};
use super::*;
use proptest::prelude::*;

/// The draft's words and one view of them, joined as the kit joins them: each edit the model
/// hands over goes to the draft at the view's revision, and the view follows each write of the
/// draft by its log (`history::path`).
pub(super) struct Doc {
    pub words: String,
    pub versions: Versions,
    pub model: NoteModel,
    pub at: BodyRevision,
}

impl Doc {
    pub fn new(source: &str) -> Self {
        let mut words = String::new();
        let mut versions = Versions::new();
        versions.reset(&mut words, source);
        let at = versions.revision();
        Self {
            model: NoteModel::new(words.clone()),
            words,
            versions,
            at,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.versions.snapshot(&self.words)
    }

    /// The model's edit goes to the draft, which must take it.
    fn hand(&mut self, taken: Taken) -> Taken {
        if let Taken::Edited(edit) = &taken {
            let applied = self.versions.edit(&mut self.words, self.at, edit.clone());
            assert!(!applied.carried, "the view's words are the draft's");
            self.at = applied.revision;
            assert_eq!(
                self.words,
                self.model.source(),
                "the view caches the draft's words"
            );
        }
        taken
    }

    /// The view holds `text`: its input replaced the bytes `typed` gives (`input_range`).
    pub fn take(&mut self, text: &str, selection: ViewSelection) -> Taken {
        // As the text area: a caret move reports no replacement.
        let replaced = self
            .model
            .view()
            .filter(|view| view.text != text)
            .map(|view| input_range(view.text, text, view.selection.range().start));
        let taken = self.model.take_view(text, selection, replaced);
        self.hand(taken)
    }

    pub fn toggle(&mut self, at: usize) -> bool {
        match self.model.toggle_task(NoteByte::new(at)) {
            Some(edit) => {
                self.hand(Taken::Edited(edit));
                true
            }
            None => false,
        }
    }

    /// The view follows the draft (nothing when it is at the draft's revision).
    pub fn follow(&mut self) {
        let snapshot = self.snapshot();
        if self.at == snapshot.revision {
            return;
        }
        // The model's one view asks for every step it takes.
        match history::path(&snapshot, self.at, Some(snapshot.revision)) {
            Some(changes) => self
                .model
                .follow(&snapshot.words, Follow::Changes(&changes)),
            None => self.model.follow(&snapshot.words, Follow::Whole),
        }
        self.at = snapshot.revision;
    }

    pub fn undo(&mut self) -> bool {
        let done = self.versions.undo(&mut self.words).is_some();
        self.follow();
        done
    }

    pub fn redo(&mut self) -> bool {
        let done = self.versions.redo(&mut self.words).is_some();
        self.follow();
        done
    }

    /// The app's own write.
    pub fn own(&mut self, new: &str, after: Option<(Range<usize>, bool)>) {
        self.versions.own(&mut self.words, new, after);
        self.follow();
    }

    /// An act's write, or words from the file.
    pub fn reset(&mut self, new: &str) {
        self.versions.reset(&mut self.words, new);
        self.follow();
    }

    pub fn steps(&self) -> (usize, usize) {
        self.versions.steps()
    }
}

/// The bytes of `old` a test's input replaced to give `new`, as a text area reports a typed
/// key: the replacement starts no later than `start` (the selection's start before it), and
/// the bytes around it are the same. The tests' own record of what they typed.
pub(super) fn input_range(old: &str, new: &str, start: usize) -> Range<usize> {
    let (prefix, suffix) = common(old, new, start);
    prefix..old.len() - suffix
}

/// Whether byte `at` is in the middle of a separator (between two segments).
fn in_separator(segments: &[Segment], at: usize) -> bool {
    segments
        .windows(2)
        .any(|pair| pair[0].text.end < at && at < pair[1].text.start)
}

/// A caret position of `source`, from a number: a character boundary not in a separator.
fn caret_position(source: &str, pick: usize) -> usize {
    let segments = segments(source);
    let at = boundary(source, pick);
    if in_separator(&segments, at) {
        at - 1
    } else {
        at
    }
}

/// The segments of `source` cover it (M1).
fn check_cover(source: &str) {
    let segments = segments(source);
    assert_eq!(segments[0].text.start, 0, "the first starts at 0");
    assert_eq!(
        segments.last().unwrap().text.end,
        source.len(),
        "the last ends at the end"
    );
    for pair in segments.windows(2) {
        let separator = &source[pair[0].text.end..pair[1].text.start];
        assert!(
            separator == "\n",
            "one line ending between {pair:?} in {source:?}: {separator:?}"
        );
        assert!(
            !(pair[0].kind == BlockKind::Blank && pair[1].kind == BlockKind::Blank),
            "two blank runs in a row in {source:?}"
        );
    }
    for segment in &segments {
        let start = segment.text.start;
        assert!(
            start == 0 || source.as_bytes()[start - 1] == b'\n',
            "{segment:?} starts at a line start in {source:?}"
        );
        // A mark is an item's, on its first line, after its indentation and quote marks. It
        // ends after a separator or at the end of an empty first line.
        if let Some(mark) = &segment.mark {
            let first_line = source[segment.text.clone()]
                .find('\n')
                .map_or(segment.text.end, |newline| start + newline);
            assert_eq!(segment.kind, BlockKind::Item, "{segment:?} in {source:?}");
            assert!(
                start <= mark.start && mark.start < mark.end && mark.end <= first_line,
                "{segment:?} has its mark on its first line in {source:?}"
            );
            assert!(
                source[start..mark.start]
                    .chars()
                    .all(|c| matches!(c, ' ' | '\t' | '>'))
                    && (source[..mark.end].ends_with([' ', '\t']) || mark.end == first_line),
                "{segment:?}: indentation before the mark, then a separator or line end, in {source:?}"
            );
        }
        if segment.kind == BlockKind::Blank {
            assert!(
                source[segment.text.clone()]
                    .split('\n')
                    .all(|line| line.chars().all(|c| matches!(c, ' ' | '\t' | '>'))),
                "a blank run holds only blank lines (spaces, tabs, quote marks): {segment:?} in \
                 {source:?}"
            );
        }
    }
    let mut joined = String::new();
    for (n, segment) in segments.iter().enumerate() {
        joined.push_str(&source[segment.text.clone()]);
        if let Some(next) = segments.get(n + 1) {
            joined.push_str(&source[segment.text.end..next.text.start]);
        }
    }
    assert_eq!(
        joined, source,
        "the texts joined by their separators give the source"
    );
    // Every caret position outside a line ending's middle is in exactly one segment.
    for at in 0..=source.len() {
        if !source.is_char_boundary(at) || in_separator(&segments, at) {
            continue;
        }
        let holders = segments
            .iter()
            .filter(|segment| segment.text.start <= at && at <= segment.text.end)
            .count();
        assert_eq!(holders, 1, "caret {at} in {source:?}");
        let holder = &segments[owner(&segments, at)];
        assert!(holder.text.start <= at && at <= holder.text.end);
    }
}

fn texts(source: &str) -> Vec<(&str, BlockKind)> {
    segments(source)
        .iter()
        .map(|segment| (&source[segment.text.clone()], segment.kind))
        .collect()
}

/// M1, by examples: each leaf block is one segment, and each free run of blank lines is one.
#[test]
fn each_leaf_block_and_blank_run_is_one_segment() {
    use BlockKind::*;
    let source = "\n\n# Title\n\nWords on\ntwo lines.\n\n\n- a\n- [ ] b\n  more of b\n  - c\n- loose\n\n  second\n\n> q\n> r\n>\n> s\n\n| a | b |\n| - | - |\n| 1 | 2 |\n```\ncode\n\nmore\n```\n---\n<!-- splat:check journey=j-1 at=12 sum=9f3a -->\nlast";
    assert_eq!(
        texts(source),
        [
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
            ("", Blank),
            ("| a | b |\n| - | - |\n| 1 | 2 |", Table),
            ("```\ncode\n\nmore\n```", Code),
            ("---", Rule),
            ("<!-- splat:check journey=j-1 at=12 sum=9f3a -->", Html),
            ("last", Paragraph),
        ]
    );
    // Each item's mark: from its marker to its words, a task's box among them.
    let marks: Vec<_> = segments(source)
        .iter()
        .filter_map(|segment| segment.mark.clone().map(|mark| &source[mark]))
        .collect();
    assert_eq!(marks, ["- ", "- [ ] ", "- ", "- "], "each item's mark");
    // An empty item has a mark even without a separator. A different block on the first
    // line can still need to open as raw source.
    let source = "-\n- # h\n- > q\n- \\*x\n- [ ]\n- - a\n> - q\n1.  one\n- [x] \n- ";
    let marks: Vec<_> = segments(source)
        .iter()
        .map(|segment| segment.mark.clone().map(|mark| &source[mark]))
        .collect();
    assert_eq!(
        marks,
        [
            Some("-"),
            None,
            None,
            None,
            Some("- [ ]"),
            None,
            Some("- "),
            Some("1.  "),
            Some("- [x] "),
            Some("- ")
        ],
        "empty items keep their marks, and structural items open as source"
    );
    // An item indented by a tab is its own line's segment, as one indented by spaces is, and
    // its mark starts at its marker.
    let source = "- a\n\t- b\n\t- c\n- d";
    assert_eq!(
        texts(source),
        [
            ("- a", Item),
            ("\t- b", Item),
            ("\t- c", Item),
            ("- d", Item)
        ],
        "tab-indented items"
    );
    let marks: Vec<_> = segments(source)
        .iter()
        .filter_map(|segment| segment.mark.clone().map(|mark| &source[mark]))
        .collect();
    assert_eq!(marks, ["- "; 4], "tab-indented items' marks");
    // A block the caller manages is one segment, whatever it holds: a Splat data call-out
    // (its lines, a list and a blank quote line inside) and a Splat comment.
    fn managed(block: &str) -> Option<String> {
        block
            .starts_with("> [!note]- Splat data")
            .then(|| "Splat data".to_owned())
            .or_else(|| {
                block
                    .starts_with("<!-- splat:")
                    .then(|| "Splat rolls".to_owned())
            })
    }
    let source = "Words.\n\n> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14\n\n> An ordinary quote.\n\n<!-- splat:rolls d20 -->\nlast";
    let kinds: Vec<_> = segments_with(source, Some(managed))
        .iter()
        .map(|segment| (&source[segment.text.clone()], segment.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Words.", Paragraph),
            ("", Blank),
            ("> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14", Managed),
            ("", Blank),
            ("> An ordinary quote.", Paragraph),
            ("", Blank),
            ("<!-- splat:rolls d20 -->", Managed),
            ("last", Paragraph),
        ]
    );
    assert_eq!(
        texts(">"),
        [(">", Blank)],
        "the only line is an empty quote"
    );
    assert_eq!(texts(""), [("", Blank)], "an empty source is one blank run");
    assert_eq!(
        texts("a\n"),
        [("a", Paragraph), ("", Blank)],
        "a last newline"
    );
    // A line of only quote marks that a block holds is that block's: a paragraph's lazy line,
    // an indented code block's first line. A nested quote's empty line is a blank run.
    assert_eq!(
        texts("Lazy\n    >\n\n    >\n    x\n\n> > a\n> >\n> > b"),
        [
            ("Lazy\n    >", Paragraph),
            ("", Blank),
            ("    >\n    x", Code),
            ("", Blank),
            ("> > a", Paragraph),
            ("> >", Blank),
            ("> > b", Paragraph),
        ],
        "lines of quote marks"
    );
    // The parse decides, not the characters: a tight item's line of `>` lies in no paragraph
    // and no quote, so it is the item's words; a quote's first line of `>` alone is blank.
    assert_eq!(
        texts("- Alder\n      >\n  reed\n- Fir\n\n>\n> Ash"),
        [
            ("- Alder\n      >\n  reed", Item),
            ("- Fir", Item),
            ("\n>", Blank),
            ("> Ash", Paragraph),
        ],
        "a line of quote marks is blank only in a quote"
    );
    for source in [
        "",
        "\n\n\n",
        "```\nunclosed\n\nstill code",
        "<!-- open\n\nstill comment\n",
        "    code\n\n    more\n\npara",
        "<div>\nhtml\n</div>\n\nnext",
        "Lazy\n    >\n\n    >\n    x\n\n> > a\n> >\n> > b",
    ] {
        check_cover(source);
    }
}

/// M2: the seat is the segments the selection touches.
#[test]
fn the_seat_is_the_segments_the_selection_touches() {
    let source = "# T\n\nOne.\n\nTwo.\n\nThree.\n";
    let at = |words: &str| source.find(words).unwrap();
    let one = seat(source, Selection::caret(at("One") + 1));
    assert_eq!(&source[one.range()], "One.");
    let span = seat(source, Selection::of(at("One")..at("Three") + 2, true));
    assert_eq!(&source[span.range()], "One.\n\nTwo.\n\nThree.");
    // The caret at a segment's text end is in it; one byte on is the next segment.
    // A byte outside the seat has no place in it.
    assert_eq!(one.seat(NoteByte::new(0)), None, "a byte before the seat");
    assert_eq!(
        one.seat(NoteByte::new(source.len())),
        None,
        "a byte after it"
    );
    let end = at("One") + 4;
    assert_eq!(&source[seat(source, Selection::caret(end)).range()], "One.");
    assert_eq!(&source[seat(source, Selection::caret(end + 1)).range()], "");

    // The first keystroke after a bare list mark supplies its separator in Source too.
    let mut doc = Doc::new("-");
    doc.model.toggle_source();
    doc.model.set_typing_caret(doc.model.byte(1));
    type_at(&mut doc, "Key");
    assert_eq!(doc.words, "- Key");
    assert!(doc.undo());
    assert_eq!(doc.words, "-");
}

proptest! {
    // No regression files: a failure prints its smallest input.
    #![proptest_config(ProptestConfig {
        cases: 400,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// M1: the segments cover every caret position once, start at line starts, and give the
    /// source again.
    #[test]
    fn segments_cover_the_source(source in note()) {
        check_cover(&source);
    }

    /// M2: the seat is the union of the segments that hold any position of the selection.
    #[test]
    fn seat_matches_the_touched_segments(source in note(), a in any::<usize>(), b in any::<usize>()) {
        let (a, b) = (caret_position(&source, a), caret_position(&source, b));
        let got = seat(&source, Selection { anchor: NoteByte(a), head: NoteByte(b) });
        let segments = segments(&source);
        let (low, high) = (a.min(b), a.max(b));
        let held: Vec<&Segment> = segments
            .iter()
            .filter(|s| (low..=high).any(|at| s.text.start <= at && at <= s.text.end))
            .collect();
        // From the first one's words when it is an item and the selection does not reach into
        // its mark.
        let first = held.first().unwrap();
        let start = match &first.mark {
            Some(mark) if low >= mark.end => mark.end,
            _ => first.text.start,
        };
        prop_assert_eq!(got.start().get(), start);
        prop_assert_eq!(got.end().get(), held.last().unwrap().text.end);
    }

    /// M3: an edit of the seat changes only the seat's bytes.
    #[test]
    fn an_edit_changes_only_the_seat(
        source in note(),
        caret in any::<usize>(),
        a in any::<usize>(),
        b in any::<usize>(),
        words in "[a-z\n#*>|`ü-]{0,8}",
    ) {
        let mut model = NoteModel::new(source.clone());
        model.set_selection(Selection::caret(boundary(&source, caret)));
        let seat = model.seat().unwrap();
        let view = model.view().unwrap().text.to_owned();
        let (a, b) = (boundary(&view, a), boundary(&view, b));
        let (low, high) = (a.min(b), a.max(b));
        let edited = format!("{}{}{}", &view[..low], words, &view[high..]);
        let caret = SeatByte::new(low + words.len());
        model.take_view(&edited, ViewSelection { anchor: caret, head: caret }, Some(low..high));
        let now = model.source();
        prop_assert_eq!(&now[..seat.start().get()], &source[..seat.start().get()]);
        let tail = source.len() - seat.end().get();
        prop_assert_eq!(&now[now.len() - tail..], &source[seat.end().get()..]);
        prop_assert_eq!(&now[seat.start().get()..now.len() - tail], edited.as_str());
    }

    /// M4: Undo walks back through exact bytes and selections, each the state before one of
    /// the edits, newest first, to the start; Redo walks forward to the last edit's state.
    #[test]
    fn undo_and_redo_give_back_exact_bytes(source in note(), ops in prop::collection::vec(op(), 1..20)) {
        let mut doc = Doc::new(&source);
        let source = doc.words.clone();
        doc.model.open();
        // Undo must also restore whether the DM was editing one cell or the whole block.
        let state = |model: &NoteModel| (model.source().to_owned(), model.selection(), model.seat());
        let mut befores = Vec::new();
        let mut last = None;
        for op in ops {
            match op {
                Op::Move(pick) => {
                    let at = boundary(doc.model.source(), pick);
                    doc.model.set_selection(Selection::caret(at));
                }
                Op::Edit(a, b, words) => {
                    let before = state(&doc.model);
                    let text = doc.model.view().unwrap().text.to_owned();
                    let (a, b) = (boundary(&text, a), boundary(&text, b));
                    let (low, high) = (a.min(b), a.max(b));
                    let edited = format!("{}{}{}", &text[..low], words, &text[high..]);
                    let caret = SeatByte::new(low + words.len());
                    if matches!(
                        doc.take(&edited, ViewSelection { anchor: caret, head: caret }),
                        Taken::Edited(_)
                    ) {
                        befores.push(before);
                        last = Some((doc.model.source().to_owned(), doc.model.selection()));
                    }
                    doc.model.settle();
                }
            }
        }
        prop_assert!(doc.steps().0 <= befores.len());
        prop_assert!(doc.versions.replays(&doc.words));
        let mut index = befores.len();
        while doc.undo() {
            let restored = state(&doc.model);
            // The state is one of the befores, older than the last one found.
            let found = befores[..index].iter().rposition(|before| *before == restored);
            prop_assert!(found.is_some(), "Undo gave a state no edit started from: {:?}", restored);
            index = found.unwrap();
            if doc.model.active_cell().is_none() {
                prop_assert_eq!(doc.model.seat(), Some(super::seat(doc.model.source(), doc.model.selection().unwrap())));
            }
        }
        prop_assert_eq!(doc.model.source(), source.as_str(), "Undo went back to the start");
        while doc.redo() {}
        if let Some(last) = last {
            prop_assert_eq!((doc.model.source().to_owned(), doc.model.selection()), last);
        }
    }

    /// M5: a caret move changes no byte and adds no step.
    #[test]
    fn a_caret_move_changes_no_byte(source in note(), first in any::<usize>(), then in any::<usize>(), view_at in any::<usize>()) {
        let mut doc = Doc::new(&source);
        let source = doc.words.clone();
        doc.model.set_selection(Selection::caret(boundary(&source, first)));
        let steps = doc.steps();
        doc.model.set_selection(Selection::caret(boundary(&source, then)));
        let text = doc.model.view().unwrap().text.to_owned();
        let at = SeatByte::new(boundary(&text, view_at));
        let taken = doc.take(&text, ViewSelection { anchor: at, head: at });
        prop_assert!(!matches!(taken, Taken::Edited(_)), "a caret move is no edit");
        doc.model.settle();
        prop_assert_eq!(doc.model.source(), source.as_str());
        prop_assert_eq!(doc.steps(), steps);
    }
}

#[derive(Clone, Debug)]
enum Op {
    Move(usize),
    Edit(usize, usize, String),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        any::<usize>().prop_map(Op::Move),
        (any::<usize>(), any::<usize>(), "[a-c\n ü]{0,3}").prop_map(|(a, b, w)| Op::Edit(a, b, w)),
    ]
}

/// Type `words` over the selection, as the view would.
fn type_at(doc: &mut Doc, words: &str) {
    let view = doc.model.view().unwrap();
    let text = view.text.to_owned();
    let range = view.selection.range();
    let edited = format!("{}{}{}", &text[..range.start], words, &text[range.end..]);
    let caret = SeatByte::new(range.start + words.len());
    doc.take(
        &edited,
        ViewSelection {
            anchor: caret,
            head: caret,
        },
    );
    doc.model.settle();
}

/// Backspace at the caret: the character before it goes.
fn backspace(doc: &mut Doc) {
    let view = doc.model.view().unwrap();
    let text = view.text.to_owned();
    let at = view.selection.head.get();
    let back = text[..at].chars().last().map_or(0, char::len_utf8);
    let edited = format!("{}{}", &text[..at - back], &text[at..]);
    let caret = SeatByte::new(at - back);
    doc.take(
        &edited,
        ViewSelection {
            anchor: caret,
            head: caret,
        },
    );
    doc.model.settle();
}

/// M4: the joining rule. Typing that goes on joins; a caret move, a newline, a delete after
/// typing (and typing after a delete) start a new step. A program's own replace is one step;
/// any other replace ends the history.
#[test]
fn typing_joins_and_a_move_or_newline_starts_a_step() {
    let mut doc = Doc::new("Road.\n\nWolves.\n");
    doc.model.set_selection(Selection::caret(4));
    for letter in ["a", "b", "c"] {
        type_at(&mut doc, letter);
    }
    assert_eq!(doc.model.source(), "Roadabc.\n\nWolves.\n");
    assert_eq!(doc.steps(), (1, 0), "typing that goes on is one step");
    // A caret move ends it.
    doc.model.set_selection(Selection::caret(7));
    type_at(&mut doc, "d");
    assert_eq!(doc.steps(), (2, 0), "after a move, a new step");
    // A newline is a step of its own, and typing after it another.
    type_at(&mut doc, "\n");
    type_at(&mut doc, "e");
    type_at(&mut doc, "f");
    assert_eq!(doc.steps(), (4, 0));
    assert_eq!(doc.model.source(), "Roadabcd\nef.\n\nWolves.\n");
    // A delete after typing starts a step; deletes that go on join it.
    backspace(&mut doc);
    assert_eq!(doc.steps(), (5, 0), "a delete after typing");
    backspace(&mut doc);
    assert_eq!(doc.steps(), (5, 0), "a delete that goes on joins");
    // Typing after a delete starts a step.
    type_at(&mut doc, "g");
    assert_eq!(doc.steps(), (6, 0), "typing after a delete");
    let typed = doc.model.source().to_owned();
    assert_eq!(typed, "Roadabcd\ng.\n\nWolves.\n");
    // Undo and Redo step by step, the selection with the bytes.
    assert!(doc.undo());
    assert_eq!(doc.model.source(), "Roadabcd\n.\n\nWolves.\n", "the g went");
    assert_eq!(doc.model.selection(), Some(Selection::caret(9)));
    assert!(doc.undo());
    assert_eq!(
        doc.model.source(),
        "Roadabcd\nef.\n\nWolves.\n",
        "both deletes came back"
    );
    assert!(doc.redo());
    assert!(doc.redo());
    assert_eq!(doc.model.source(), typed);
    // A new edit ends Redo.
    doc.undo();
    type_at(&mut doc, "h");
    assert_eq!(doc.steps().1, 0, "a new edit ends Redo");
    assert!(!doc.redo());
    let before_key = (doc.model.source().to_owned(), doc.model.selection());
    let steps = doc.steps().0;
    let strong = |doc: &mut Doc| {
        doc.model
            .markdown_key(markdown_keys::MarkdownKey::Strong, |_, _| true)
    };
    // No marks or steps until typing starts. Then the marks and letters are one step,
    // separate from the word typed just before Ctrl+B.
    let revision = doc.model.revision();
    assert!(strong(&mut doc).is_none());
    assert_eq!(doc.model.revision(), revision);
    assert_eq!(doc.model.source(), before_key.0);
    for letter in ["F", "é", "e"] {
        type_at(&mut doc, letter);
    }
    let marked = before_key.0.replace("h.", "h**Fée**.");
    assert_eq!(doc.model.source(), marked);
    assert_eq!(doc.steps().0, steps + 1);
    assert!(doc.undo());
    assert_eq!(
        (doc.model.source().to_owned(), doc.model.selection()),
        before_key
    );
    assert!(doc.redo());
    assert_eq!(doc.model.source(), marked);
    assert!(doc.undo());
    // In literal Source each Markdown command has its own step. The second Ctrl+B
    // removes the empty pair, a delete that a Backspace next to it could join.
    doc.model.toggle_source();
    let edit = strong(&mut doc).expect("the key acts at the caret");
    doc.hand(Taken::Edited(edit));
    assert_eq!(
        doc.steps().0,
        steps + 1,
        "a Markdown key after typing is a step of its own"
    );
    let edit = strong(&mut doc).expect("the key removes the pair");
    doc.hand(Taken::Edited(edit));
    assert_eq!(doc.model.source(), before_key.0, "the empty pair went");
    backspace(&mut doc);
    assert_eq!(
        doc.steps().0,
        steps + 3,
        "a delete after a Markdown key is a step of its own"
    );
    assert!(doc.undo() && doc.undo() && doc.undo());
    doc.model.toggle_source();
    assert_eq!(
        (doc.model.source().to_owned(), doc.model.selection()),
        before_key,
        "Undo of the key gives back the words and the selection"
    );
    // The find's replace (Ctrl+H): the ranges still a match become the words, all as one step,
    // the caret after the last; a range no longer a match, or out of order, is left. Undo gives
    // back the exact words and the selection.
    let before = (doc.model.source().to_owned(), doc.model.selection());
    let steps = doc.steps().0;
    let wolves = before.0.find("Wolves").expect("the words");
    let (edit, count) = doc
        .model
        .replace_matches(
            &[0..4, 5..6, wolves..wolves + 6, 1..3],
            "Fox",
            |words, range| matches!(&words[range.clone()], "Road" | "Wolves"),
        )
        .made
        .expect("two ranges are still matches");
    assert_eq!(count, 2);
    doc.hand(Taken::Edited(edit));
    let replaced = before
        .0
        .replacen("Road", "Fox", 1)
        .replacen("Wolves", "Fox", 1);
    assert_eq!(doc.model.source(), replaced);
    let caret = replaced.rfind("Fox").expect("the last replace") + 3;
    assert_eq!(doc.model.selection(), Some(Selection::caret(caret)));
    assert_eq!(doc.steps().0, steps + 1, "a replace is one step");
    assert!(doc.undo());
    assert_eq!(
        (doc.model.source().to_owned(), doc.model.selection()),
        before,
        "Undo of the replace gives back the words and the selection"
    );
    assert!(
        doc.model
            .replace_matches(std::slice::from_ref(&(0..4)), "Fox", |_, _| false)
            .made
            .is_none(),
        "no match left: nothing changes"
    );
    assert_eq!(doc.model.source(), before.0);
    let mut links = NoteModel::new("[[Gate]] [Gate][] [Gate] [Gate](path) Gate\n\n[Gate]: keep.md");
    let matches: Vec<_> = links
        .source()
        .match_indices("Gate")
        .take(5)
        .map(|(at, _)| at..at + 4)
        .collect();
    let (_, changed) = links
        .replace_matches(&matches, "Door", |_, _| true)
        .made
        .unwrap();
    assert_eq!(changed, 2);
    let door = links.source().find("Door").unwrap();
    assert!(
        links
            .replace_matches(std::slice::from_ref(&(door..door + 4)), "A]", |_, _| true)
            .made
            .is_none(),
        "Replace must not break a link label"
    );
    assert_eq!(
        links.source(),
        "[[Gate]] [Gate][] [Gate] [Door](path) Door\n\n[Gate]: keep.md"
    );
    let mut embed = NoteModel::new("![[Gate]] and ![[Gate|Gate]]");
    let hits: Vec<_> = embed
        .source()
        .match_indices("Gate")
        .map(|(i, _)| i..i + 4)
        .collect();
    embed.open();
    embed.replace_matches(&hits, "Door", |_, _| true);
    assert_eq!(
        embed.source(),
        "![[Gate]] and ![[Gate|Door]]",
        "keep the embed targets"
    );
    // A multi-block selection shows the table's punctuation. Only explicit
    // Source permits Replace to edit a destination along with a label.
    let grid =
        "Meet Jon\n\n| Who | Where |\n| --- | --- |\n| [[Jon Reed\\|Jack]] | [Jon](Jon.md) |";
    let mut all = NoteModel::new(grid);
    all.set_selection(all.select(0..grid.len(), false));
    let names: Vec<_> = grid
        .match_indices("Jon")
        .map(|(at, _)| at..at + 3)
        .collect();
    all.replace_matches(&names, "Sam", |_, _| true);
    assert_eq!(
        all.source(),
        grid.replace("Meet Jon", "Meet Sam")
            .replace("[Jon]", "[Sam]"),
        "Select all must protect both destinations"
    );
    all.replace_matches(&names[2..3], "", |_, _| true);
    assert!(
        !all.source().contains("Jon.md"),
        "deleting a whole label removes its link"
    );
    let targets = "[](/Jon) ![](Jon.png) [Jack][name] <https://Jon.example> <Jon@example.org>\n\n[name]: Jon.md";
    let mut hidden = NoteModel::new(targets);
    hidden.set_selection(hidden.select(0..targets.len(), false));
    let hits: Vec<_> = targets
        .match_indices("Jon")
        .map(|(i, _)| i..i + 3)
        .collect();
    hidden.replace_matches(&hits, "Sam", |_, _| true);
    assert_eq!(hidden.source(), targets, "protect unlabelled destinations");
    hidden.toggle_source();
    hidden.replace_matches(&hits, "Sam", |_, _| true);
    assert_eq!(
        hidden.source(),
        targets.replace("Jon", "Sam"),
        "Source can change destinations"
    );
    // Find can replace a destination outside the active paragraph in Source.
    // Even a stale set of whole-note matches cannot change another section.
    let body = "Jon above.\n\nStart here.\n\n[Boat](Jon.md)\n\nBelow Jon.";
    let mut section =
        NoteModel::new(body).with_part(PartRule::Bounded(std::rc::Rc::new(|words| {
            words.find("Start here.").unwrap()..words.find("\nBelow Jon.").unwrap_or(words.len())
        })));
    section.set_selection(section.caret(body.find("Start here.").unwrap()));
    section.toggle_source();
    let hits: Vec<_> = body.match_indices("Jon").map(|(i, _)| i..i + 3).collect();
    let (_, changed) = section
        .replace_matches(&hits, "Sam", |_, _| true)
        .made
        .unwrap();
    assert_eq!(changed, 1);
    assert_eq!(section.source(), body.replace("Jon.md", "Sam.md"));
    let source = "[[Ford|Mara]]\n\n| Name | Promise |\n| --- | --- |\n| Mara | [Mara](port.md) |";
    let mut table = Doc::new(source);
    let hits: Vec<_> = source
        .match_indices("Mara")
        .map(|(i, _)| i..i + 4)
        .collect();
    let result = table.model.replace_matches(&hits, "Mara|Mist", |_, _| true);
    assert_eq!(result.kept_cells, 2, "protect cell boundaries");
    let (edit, count) = result.made.expect("a pipe is safe in an ordinary alias");
    assert_eq!(count, 1);
    table.hand(Taken::Edited(edit));
    assert_eq!(table.words, source.replacen("Mara", "Mara|Mist", 1));
    assert!(table.undo());
    assert_eq!(table.words, source);
    for with in ["a\nb", "a\rb", "a|b"] {
        let report = table.model.replace_matches(&hits[1..], with, |_, _| true);
        assert!(report.made.is_none(), "{with:?} would split a cell");
        assert_eq!(table.model.source(), source);
    }
    let cell = table.model.table_at(hits[1].start).unwrap().cell(1, 0);
    // A click outside the table before each step must not turn a cell into
    // a source editor. Find would then see the neighbouring link's target.
    let mut typed = Doc::new(source);
    assert!(typed.model.open_cell(cell, hits[1].end));
    type_at(&mut typed, "!");
    typed.model.set_selection(Selection::caret(0));
    assert!(typed.undo());
    assert_eq!(typed.words, source);
    assert_eq!(
        typed.model.active_cell(),
        Some(cell),
        "Undo cell typing after leaving the table"
    );
    typed.model.set_selection(Selection::caret(0));
    assert!(typed.redo());
    assert_eq!(
        typed.model.view().unwrap().text,
        "Mara!",
        "Redo cell typing after leaving the table"
    );
    typed.take("Mara!", ViewSelection::of(0..4, false));
    let bold = typed
        .model
        .markdown_key(markdown_keys::MarkdownKey::Strong, |_, _| true)
        .unwrap();
    typed.hand(Taken::Edited(bold));
    typed.model.set_selection(Selection::caret(0));
    assert!(typed.undo());
    assert_eq!(
        typed.model.active_cell(),
        Some(cell),
        "Undo a style in a cell"
    );
    let pick = typed
        .model
        .pick(hits[1].clone(), "[Mara](ford.md)", LinkEdit::Insert)
        .unwrap();
    typed.hand(Taken::Edited(pick));
    typed.model.set_selection(Selection::caret(0));
    assert!(typed.undo());
    assert_eq!(
        typed.model.active_cell(),
        Some(cell),
        "Undo a link in a cell"
    );
    // Replacing a word above the table moves it. Undo from the paragraph
    // returns to the cell where the search started.
    assert!(table.model.open_cell(cell, hits[1].start));
    let (edit, _) = table
        .model
        .replace_matches(&hits[..1], "Rowan", |_, _| true)
        .made
        .unwrap();
    table.hand(Taken::Edited(edit));
    assert!(table.undo());
    assert_eq!(
        table.model.active_cell(),
        Some(cell),
        "Undo returns to the original cell"
    );
    table.model.table_source();
    let (edit, _) = table
        .model
        .replace_matches(&hits[1..], "Rowan", |_, _| true)
        .made
        .unwrap();
    table.hand(Taken::Edited(edit));
    assert_eq!(
        table.model.active_cell(),
        None,
        "keep the whole table open as source"
    );
    assert!(table.undo());
    assert_eq!(table.model.active_cell(), None);
    assert!(table.redo());
    assert_eq!(table.model.active_cell(), None);
    let mut resting = Doc::new(source);
    let (edit, _) = resting
        .model
        .replace_matches(&hits, "Rowan", |_, _| true)
        .made
        .unwrap();
    resting.hand(Taken::Edited(edit));
    assert!(resting.undo() && resting.redo());
    assert_eq!(
        resting.model.view().unwrap().text,
        "[Rowan](port.md)",
        "Redo after Replace before the first click reopens one cell"
    );
    let plain = "Count|Promise\n---|---\nFive|Return the key\nTen|Sail";
    let at = plain.find("Five").unwrap();
    for with in ["", "Five\\", "> 5"] {
        let mut table = NoteModel::new(plain);
        let result = table.replace_matches(std::slice::from_ref(&(at..at + 4)), with, |_, _| true);
        assert_eq!(result.kept_cells, 1, "preserve the row for {with:?}");
        assert_eq!(table.source(), plain);
    }
    let mut styled = Doc::new("The **last boat** and ***last boat*** leave.");
    let hits: Vec<_> = styled
        .words
        .match_indices("last boat")
        .map(|(i, s)| i..i + s.len())
        .collect();
    for (range, with) in [(6..15, "*"), (6..15, " first"), (6..10, ""), (11..15, "")] {
        let result = styled
            .model
            .replace_matches(std::slice::from_ref(&range), with, |_, _| true);
        assert!(result.made.is_none(), "keep stars next to words");
    }
    let (edit, count) = styled
        .model
        .replace_matches(&hits, "", |_, _| true)
        .made
        .unwrap();
    assert_eq!(count, 2);
    styled.hand(Taken::Edited(edit));
    assert_eq!(styled.words, "The  and  leave.", "remove whole spans");
    assert!(styled.undo());
    assert_eq!(styled.words, "The **last boat** and ***last boat*** leave.");
    for (source, expected) in [
        ("**MaraMara**", ""),
        ("[Mara](Mara.md)", "[](.md)"),
        ("[[Mara|Mara]]", "[[|]]"),
    ] {
        let mut note = NoteModel::new(source);
        note.open();
        note.toggle_source();
        let hits: Vec<_> = source
            .match_indices("Mara")
            .map(|(i, s)| i..i + s.len())
            .collect();
        let (_, count) = note.replace_matches(&hits, "", |_, _| true).made.unwrap();
        assert_eq!(count, 2);
        assert_eq!(note.source(), expected);
    }
    // A program's own replace is one step that Undo takes back, the selection with it.
    let before = (doc.model.source().to_owned(), doc.model.selection());
    let words = format!("{}Ash.\n", doc.model.source());
    doc.own(&words, None);
    assert!(doc.undo());
    assert_eq!(
        (doc.model.source().to_owned(), doc.model.selection()),
        before
    );
    // An act's write or words from the file (a reload, a discard) end the history.
    doc.reset("From disk.\n");
    assert_eq!(doc.steps(), (0, 0));
    assert!(!doc.undo());
    assert_eq!(doc.model.source(), "From disk.\n");

    // Continuous typing breaks between words. Undo, then a correction, must
    // leave the earlier words in their own step, including the replaced selection.
    let mut doc = Doc::new("Old");
    let selected = Selection::of(0..3, true);
    doc.model.set_selection(selected);
    let first = "Mara found the missing silver key in the flour sack by the old quay. Jon took the";
    for letter in first.chars().chain(" ferry".chars()) {
        type_at(&mut doc, &letter.to_string());
    }
    assert!(doc.undo());
    assert_eq!(doc.words, first);
    assert_eq!(doc.model.selection(), Some(Selection::caret(first.len())));
    type_at(&mut doc, "!");
    assert_eq!(doc.steps(), (2, 0));
    assert!(doc.undo());
    assert_eq!(doc.words, first);
    assert!(doc.undo());
    assert_eq!(doc.words, "Old");
    assert_eq!(doc.model.selection(), Some(selected));

    // No spaces: stop joining even in the middle of a run. Never split a single input.
    let run = "é".repeat(63);
    type_at(&mut doc, &run);
    type_at(&mut doc, "雪");
    assert!(doc.undo());
    assert_eq!(doc.words, run);
    let paste = "雪".repeat(100);
    type_at(&mut doc, &paste);
    assert_eq!(doc.words, format!("{run}{paste}"));
    assert!(doc.undo());
    assert_eq!(doc.words, run);
    assert!(doc.redo());
    assert_eq!(doc.words, format!("{run}{paste}"));
}

/// Widen and settle: the seat grows by one segment at a time (an item by its mark first) and
/// goes back to the derived one.
#[test]
fn widen_then_settle() {
    let source = "One.\nTwo.\n\nThree.\n";
    let mut model = NoteModel::new(source);
    assert!(!model.widen(Toward::Start), "at rest nothing widens");
    model.set_selection(Selection::caret(source.find("Two").unwrap()));
    assert_eq!(model.view().unwrap().text, "One.\nTwo.", "one paragraph");
    assert!(model.widen(Toward::End));
    assert_eq!(model.view().unwrap().text, "One.\nTwo.\n");
    assert!(model.widen(Toward::End));
    assert_eq!(model.view().unwrap().text, "One.\nTwo.\n\nThree.");
    assert!(!model.widen(Toward::Start), "nothing before the first");
    model.settle();
    assert_eq!(model.view().unwrap().text, "One.\nTwo.");
    assert_eq!(model.seat_kind(), Some(BlockKind::Paragraph));
    // A word move reaches past the blank run to the next words.
    assert!(model.widen_to_words(Toward::End));
    assert_eq!(model.view().unwrap().text, "One.\nTwo.\n\nThree.");
    // The last newline leaves an empty blank run after the last words.
    assert!(model.widen_to_words(Toward::End));
    assert_eq!(model.view().unwrap().text, source);
    assert!(!model.widen_to_words(Toward::End), "nothing after the last");
    // A list item opens at its words (the Reader draws its mark), unless the selection reaches
    // into the mark. Widening toward the start takes the item's own mark first.
    let source = "Intro.\n- [ ] Feed\n  - Pay\n";
    let feed = source.find("Feed").unwrap();
    let mut model = NoteModel::new(source);
    model.set_selection(Selection::caret(feed + 2));
    assert_eq!(
        model.view().unwrap().text,
        "Feed",
        "an item opens at its words"
    );
    assert_eq!(
        model.seat_kind(),
        Some(BlockKind::Item),
        "a seat at an item's words is that item"
    );
    model.set_selection(Selection::of(feed - 2..feed, false));
    assert_eq!(model.view().unwrap().text, "- [ ] Feed");
    model.set_selection(Selection::caret(feed));
    assert!(model.widen_by_mark());
    assert_eq!(model.view().unwrap().text, "- [ ] Feed");
    assert!(!model.widen_by_mark(), "the mark is in the seat");
    model.settle();
    assert!(model.widen(Toward::Start));
    assert_eq!(model.view().unwrap().text, "- [ ] Feed");
    assert!(model.widen(Toward::Start));
    assert_eq!(model.view().unwrap().text, "Intro.\n- [ ] Feed");
    model.settle();
    assert_eq!(model.view().unwrap().text, "Feed");
}

/// At rest: nothing is open and no view is shown; a write keeps it at rest; setting the
/// selection opens it there, `open` at byte 0; it never goes back.
#[test]
fn a_new_note_is_at_rest_until_it_opens() {
    let source = "# Road\n\nWolves.\n";
    let mut doc = Doc::new(source);
    assert_eq!(doc.model.mode(), Mode::AtRest);
    assert_eq!(doc.model.view(), None);
    assert_eq!(doc.take("x", ViewSelection::default()), Taken::Same);
    doc.own("# Road\n\nWolves at dusk.\n", None);
    assert_eq!(doc.model.mode(), Mode::AtRest, "a write keeps it at rest");
    assert!(doc.undo());
    assert_eq!(doc.model.mode(), Mode::AtRest, "and so does its Undo");
    assert_eq!(doc.model.source(), source);
    let mut model = doc.model;
    model.open();
    assert_eq!(model.selection(), Some(Selection::caret(0)));
    assert_eq!(model.view().unwrap().text, "# Road");
    assert_eq!(model.seat_kind(), Some(BlockKind::Heading(1)));
    let mut composed = NoteModel::new("[ford](gate.md) x");
    composed.set_selection(Selection::caret(composed.source().len()));
    let shown = "ford xy";
    let caret = ViewSelection::of(shown.len()..shown.len(), false);
    composed.take_display(shown, caret, Some(0.."ford x".len()));
    assert_eq!(
        composed.source(),
        "[ford](gate.md) xy",
        "a whole-input report preserves the link"
    );
    model.set_selection(Selection::caret(9));
    model.open();
    assert_eq!(
        model.selection(),
        Some(Selection::caret(9)),
        "open keeps an open note"
    );
    let mut other = NoteModel::new(source);
    other.set_selection(Selection::caret(10));
    assert_eq!(
        other.view().unwrap().text,
        "Wolves.",
        "a selection opens it there"
    );
    // A write that states its selection opens a note at rest there (the program placed it).
    let mut placed = Doc::new("Birch");
    placed.own("Birch\n\nAlder", Some((9..9, false)));
    placed.model.open();
    assert_eq!(placed.model.selection().unwrap().range(), 9..9);
}

/// A task box: one byte changes, in one step, and the selection stays; anything else is
/// refused.
#[test]
fn a_task_box_changes_one_byte() {
    let source = "- [ ] Feed the horses\n- [X] Pay the toll\n\nNot [ ] a task.\n";
    let mut doc = Doc::new(source);
    doc.model
        .set_selection(Selection::caret(source.find("Not").unwrap()));
    let selection = doc.model.selection();
    let first = source.find("[ ]").unwrap();
    assert!(doc.toggle(first));
    assert_eq!(
        doc.model.source(),
        source.replacen("[ ]", "[x]", 1),
        "one byte changed"
    );
    assert_eq!(doc.model.selection(), selection, "the selection stays");
    let second = source.find("[X]").unwrap();
    assert!(doc.toggle(second));
    assert!(doc.model.source().contains("- [ ] Pay"));
    assert!(
        !doc.toggle(source.find("[ ] a task").unwrap()),
        "not a list item's box"
    );
    assert!(!doc.toggle(first + 1), "not at the box's start");
    assert_eq!(doc.steps(), (2, 0));
    assert!(doc.undo());
    assert!(doc.undo());
    assert_eq!(doc.model.source(), source);
    assert_eq!(
        doc.model.selection(),
        selection,
        "Undo leaves the selection too"
    );
    // Issue 988: a press made on older words than the draft's is not carried: the box the DM
    // saw may be gone (here its item was taken out, and the next item's box is at its byte).
    let old = "- [ ] Alder\n- [ ] Birch";
    let mut view = NoteModel::new(old);
    let press = view.toggle_task(view.byte(2)).unwrap();
    let mut versions = history::Versions::new();
    let before = versions.revision();
    let mut words = old.to_owned();
    versions.reset(&mut words, "- [ ] Birch");
    versions.edit(&mut words, before, press);
    assert_eq!(words, "- [ ] Birch", "the press ticks no other item");
    assert_eq!(versions.steps(), (0, 0));
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 300,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// R2: every public move, with any number from outside, on any words, neither panics nor
    /// leaves the selection off a character boundary, out of the words or between two segments;
    /// a value kept across a change of the words no longer reads. Words that come in with
    /// `\r\n` or a lone `\r` (a load, a paste, a write) leave no `\r` in the model's words.
    #[test]
    fn no_move_panics_on_any_number(
        source in note(),
        crlf in any::<bool>(),
        steps in prop::collection::vec((0..9usize, any::<usize>(), any::<usize>(), any::<bool>()), 1..30),
    ) {
        let source = if crlf { source.replace('\n', "\r\n") } else { source };
        let mut doc = Doc::new(&source);
        for (kind, a, b, flag) in steps {
            let kept = doc.model.stamp(a);
            let words = doc.model.source().to_owned();
            // Most numbers fall inside the words (and one or two past them).
            let (a, b) = if flag { (a % (words.len() + 2), b % (words.len() + 2)) } else { (a, b) };
            match kind {
                0 => doc.model.set_selection(doc.model.caret(a)),
                1 => doc.model.set_selection(doc.model.select(a..b, flag)),
                2 => {
                    doc.toggle(a);
                }
                3 => {
                    if let Some(view) = doc.model.view() {
                        let text = view.text.to_owned();
                        let cut = boundary(&text, a);
                        // A letter, or a paste with both line endings.
                        let put = if b % 3 == 0 { "x\r\ny\rz" } else { "x" };
                        let edited = format!("{}{put}{}", &text[..cut], &text[cut..]);
                        doc.take(&edited, ViewSelection::of(b % (edited.len() + 2)..a % (edited.len() + 2), flag));
                    }
                }
                4 => {
                    doc.undo();
                }
                5 => {
                    doc.redo();
                }
                6 => {
                    doc.model.widen(if flag { Toward::Start } else { Toward::End });
                    doc.model.settle();
                }
                7 => {
                    let cut = boundary(&words, a);
                    let words = &words[..cut];
                    let words = if flag { words.replace('\n', "\r\n") } else { words.to_owned() };
                    if a % 2 == 0 { doc.own(&words, None) } else { doc.reset(&words) }
                }
                _ => {
                    doc.reset(&words);
                }
            }
            prop_assert_eq!(doc.words.as_str(), doc.model.source(), "the view caches the draft");
            prop_assert!(doc.versions.replays(&doc.words), "the history replays to the words");
            let text = doc.model.source();
            prop_assert!(!text.contains('\r'), "no \\r in the words: {:?}", text);
            if let Some(selection) = doc.model.selection() {
                for at in [selection.anchor.get(), selection.head.get()] {
                    prop_assert!(at <= text.len() && text.is_char_boundary(at));
                    prop_assert!(!in_separator(doc.model.segments(), at), "{} in a separator", at);
                }
                prop_assert!(doc.model.view().is_some());
            }
            if doc.model.source() != words {
                prop_assert_eq!(doc.model.read(&kept), None, "a kept value outlives no change");
            }
        }
    }
}

proptest! {
    /// A program write keeps the DM's selection as one the DM made: inside the new words, on
    /// character boundaries, never longer than before, and one that kept its length reads the
    /// same words (`Change::kept`).
    #[test]
    fn a_kept_selection_is_one_the_dm_made(
        old in "[a-zé€ \n]{0,40}",
        put in "[a-zé€ \n]{0,10}",
        cut in (0usize..64, 0usize..64),
        chosen in (0usize..64, 0usize..64),
        reversed in any::<bool>(),
    ) {
        let (a, b) = (boundary(&old, cut.0), boundary(&old, cut.1));
        let (from, to) = (a.min(b), a.max(b));
        let new = format!("{}{put}{}", &old[..from], &old[to..]);
        let (s, e) = (boundary(&old, chosen.0), boundary(&old, chosen.1));
        let selection = s.min(e)..s.max(e);
        let mut doc = Doc::new(&old);
        doc.model.set_selection(Selection::of(selection.clone(), reversed));
        // The model clips a selection out of line endings; the property is about the write.
        let selection = doc.model.selection().unwrap().range();
        doc.own(&new, None);
        let kept = doc.model.selection().unwrap().range();
        prop_assert!(kept.start <= kept.end && kept.end <= new.len());
        prop_assert!(new.is_char_boundary(kept.start) && new.is_char_boundary(kept.end));
        prop_assert!(kept.len() <= selection.len());
        if !kept.is_empty() {
            prop_assert_eq!(kept.len(), selection.len());
            prop_assert_eq!(&new[kept.clone()], &old[selection.clone()]);
        }
    }
}

/// A selection from inside "tower" through "noon", and "red tower" replaced by "mill", is a
/// caret at the change's end, never a range from the start.
#[test]
fn a_selection_the_change_touches_becomes_a_caret_at_its_end() {
    let old = "# Café\n\nThe scout reached the red tower at noon.\n";
    let new = old.replace("red tower", "mill");
    let start = old.find("ower").unwrap();
    let end = old.find(" at noon").unwrap() + " at noon".len();
    let mut doc = Doc::new(old);
    doc.model.set_selection(Selection::of(start..end, true));
    doc.own(&new, None);
    let at = new.find(" at noon").unwrap();
    let selection = doc.model.selection().unwrap();
    assert_eq!((selection.range(), selection.reversed()), (at..at, false));
}

/// Every move of the mode from a hold: `Hold` keeps the seat it holds; each other move ends the
/// hold and acts as on the note open at the hold's selection (the seat it held, or the derived
/// one when it held none).
#[test]
fn every_move_from_a_hold() {
    let source = "One.\n\nTwo **strong**.\n\nThree.\n";
    let model = NoteModel::new(source);
    let segments = model.segments().to_vec();
    let one = derived(&segments, Selection::caret(1));
    let two = source.find("Two").unwrap();
    let three = source.find("Three").unwrap();
    let selection = Selection::of(1..three + 2, false);
    let held = Mode::Holding {
        selection,
        seat: Some(one),
    };
    let at_rest = Mode::Holding {
        selection,
        seat: None,
    };
    let open = |selection: Selection| Mode::Open {
        selection,
        seat: derived(&segments, selection),
    };
    let other = Selection::of(two..two + 3, true);
    // Hold: the seat stays, with a seat or without one.
    assert_eq!(
        held.next(
            ModeMove::Hold(other),
            &segments,
            (0, segments.len() - 1),
            None
        ),
        Mode::Holding {
            selection: other,
            seat: Some(one)
        }
    );
    assert_eq!(
        at_rest.next(
            ModeMove::Hold(other),
            &segments,
            (0, segments.len() - 1),
            None
        ),
        Mode::Holding {
            selection: other,
            seat: None
        }
    );
    assert_eq!(
        Mode::AtRest.next(
            ModeMove::Hold(other),
            &segments,
            (0, segments.len() - 1),
            None
        ),
        Mode::Holding {
            selection: other,
            seat: None
        },
        "a hold in a note at rest holds no seat"
    );
    assert_eq!(
        open(Selection::caret(1)).next(
            ModeMove::Hold(other),
            &segments,
            (0, segments.len() - 1),
            None
        ),
        Mode::Holding {
            selection: other,
            seat: Some(one)
        },
        "a hold keeps the open block"
    );
    for from in [held, at_rest] {
        // Open and Place: that selection, its derived seat.
        assert_eq!(
            from.next(
                ModeMove::Open(other),
                &segments,
                (0, segments.len() - 1),
                None
            ),
            open(other)
        );
        assert_eq!(
            from.next(
                ModeMove::Place(other),
                &segments,
                (0, segments.len() - 1),
                None
            ),
            open(other)
        );
        // Settle: the hold's selection, its derived seat.
        assert_eq!(
            from.next(ModeMove::Settle, &segments, (0, segments.len() - 1), None),
            open(selection)
        );
    }
    // Track takes the input's seat as the edit left it. Widen grows the held seat.
    let edited = Seat {
        cell: None,
        start: NoteByte::new(one.start().get() + 1),
        end: NoteByte::new(one.end().get() + 1),
    };
    assert_eq!(
        held.next(
            ModeMove::Track(other, edited),
            &segments,
            (0, segments.len() - 1),
            None,
        ),
        Mode::Open {
            selection: other,
            seat: edited
        }
    );
    assert_eq!(
        held.next(
            ModeMove::Widen(Toward::End),
            &segments,
            (0, segments.len() - 1),
            None,
        ),
        Mode::Open {
            selection,
            seat: widened(&segments, one, Toward::End, (0, segments.len() - 1)).unwrap()
        }
    );
}

/// A hold from the open block into drawn blocks: the seat stays, the view holds the hold's part
/// in it, and the text area holding exactly that part is no move. Anything else it holds is a
/// move, which ends the hold; the hold's end takes its range as the selection, and the seat
/// derives.
#[test]
fn a_hold_shows_its_part_in_the_seat() {
    let source = "One two.\n\nThree four.\n\nFive.\n";
    let mut doc = Doc::new(source);
    let three = source.find("Three").unwrap();
    let five = source.find("Five").unwrap();
    doc.model.set_selection(Selection::caret(4));
    let seat = doc.model.seat().unwrap();
    doc.model.hold(NoteByte::new(4), NoteByte::new(five + 2));
    assert!(doc.model.holding());
    assert_eq!(doc.model.seat(), Some(seat), "the seat stays");
    let view = doc.model.view().unwrap();
    assert_eq!(view.text, "One two.");
    let clip = ViewSelection::of(4..8, false);
    assert_eq!(view.selection, clip, "the hold's part in the seat");
    assert_eq!(doc.model.drawn_selection(), vec![8..five + 2]);
    // The text area shows that part: nothing moved, and the hold goes on.
    assert_eq!(
        doc.take("One two.", clip),
        Taken::Same,
        "the text area shows the hold's part: no move"
    );
    assert!(doc.model.holding(), "the hold goes on");
    // Back toward the anchor and past it: the part follows.
    doc.model.hold(NoteByte::new(4), NoteByte::new(1));
    assert_eq!(
        doc.model.view().unwrap().selection,
        ViewSelection::of(1..4, true)
    );
    assert_eq!(doc.model.drawn_selection(), Vec::<Range<usize>>::new());
    // The text area shows another selection: a move, which ends the hold.
    doc.model.hold(NoteByte::new(4), NoteByte::new(three + 2));
    assert_eq!(
        doc.take("One two.", ViewSelection::of(2..2, false)),
        Taken::Moved
    );
    assert!(!doc.model.holding());
    assert_eq!(doc.model.selection(), Some(Selection::caret(2)));
    // The end of a hold: its range is the selection, and the blocks it touches open.
    doc.model.hold(NoteByte::new(4), NoteByte::new(three + 2));
    doc.model.end_hold(None);
    assert!(!doc.model.holding());
    assert_eq!(
        doc.model.selection(),
        Some(Selection::of(4..three + 2, false))
    );
    assert_eq!(doc.model.view().unwrap().text, "One two.\n\nThree four.");
    // A hold that runs above the seat: the Reader shows the parts on both sides.
    doc.model.set_selection(Selection::caret(three + 1));
    doc.model.hold(NoteByte::new(five + 1), NoteByte::new(1));
    assert_eq!(
        doc.model.drawn_selection(),
        vec![1..three, three + 11..five + 1]
    );
    assert_eq!(
        doc.model.view().unwrap().selection,
        ViewSelection::of(0..11, true),
        "the whole seat, the caret at its start"
    );
}

/// A hold in a note at rest: no seat and no view, the Reader shows the whole range; its end
/// opens the blocks the range touches.
#[test]
fn a_hold_at_rest_opens_at_its_end() {
    let source = "One two.\n\nThree four.\n";
    let mut doc = Doc::new(source);
    let three = source.find("Three").unwrap();
    doc.model.hold(NoteByte::new(three + 3), NoteByte::new(2));
    assert!(doc.model.holding());
    assert_eq!(doc.model.seat(), None);
    assert_eq!(doc.model.view(), None);
    assert_eq!(doc.model.drawn_selection(), vec![2..three + 3]);
    assert_eq!(doc.take("x", ViewSelection::default()), Taken::Same);
    assert!(doc.model.holding(), "no view: nothing ends it");
    doc.model.end_hold(Some(NoteByte::new(1)));
    assert_eq!(
        doc.model.selection(),
        Some(Selection::of(1..three + 3, true)),
        "the head where the release put it"
    );
    assert_eq!(doc.model.view().unwrap().text, source.trim_end());
}

/// A hold that stays inside the open block is today's selection: the same view, nothing for the
/// Reader, and its end keeps the seat.
#[test]
fn a_hold_inside_the_open_block_is_the_selection() {
    let source = "Alpha beta gamma.\n\nDelta.\n";
    let mut held = NoteModel::new(source);
    held.set_selection(Selection::caret(3));
    let mut placed = held.clone();
    held.hold(NoteByte::new(3), NoteByte::new(12));
    placed.set_selection(Selection::of(3..12, false));
    assert_eq!(held.view(), placed.view());
    assert_eq!(held.seat(), placed.seat());
    assert_eq!(held.drawn_selection(), Vec::<Range<usize>>::new());
    held.end_hold(None);
    assert_eq!(held.mode(), placed.mode());
}

/// The end of a hold takes both marks of a pair or neither: a head at a link's first drawn
/// letter takes the `[`.
#[test]
fn a_hold_ends_with_whole_pairs() {
    let source = "Ride to [the ford](ford.md) now.\n";
    let mut model = NoteModel::new(source);
    let the = source.find("the").unwrap();
    model.hold(
        NoteByte::new(source.find("now").unwrap()),
        NoteByte::new(the),
    );
    model.end_hold(None);
    let link = source.find('[').unwrap();
    assert_eq!(
        model.selection(),
        Some(Selection::of(link..source.find("now").unwrap(), true))
    );
    // In whole-note Source the destination itself is visible and selectable,
    // even when the input is still on a different paragraph.
    let words = format!("Start here.\n\n{source}");
    let mut model = NoteModel::new(&words);
    model.open();
    model.toggle_source();
    let path = words.find("ford.md").unwrap();
    model.hold(model.byte(path + 4), model.byte(path));
    model.end_hold(None);
    assert_eq!(
        model.selection(),
        Some(Selection::of(path..path + 4, true)),
        "Source keeps the exact bytes dragged in another paragraph"
    );
}

/// A hold that stays inside the seat is the source's own selection, as the text area makes it:
/// no pair rule (a range that reaches past the seat takes both marks of a pair or neither).
#[test]
fn a_hold_inside_the_seat_keeps_its_bytes() {
    let source = "A **strong** word.\n\nAfter.\n";
    let mut model = NoteModel::new(source);
    model.set_selection(Selection::caret(1));
    let inner = source.find("strong").unwrap();
    model.hold(
        NoteByte::new(inner + 2),
        NoteByte::new(source.find(" word").unwrap() + 2),
    );
    model.end_hold(None);
    assert_eq!(
        model.selection().unwrap().range(),
        inner + 2..source.find(" word").unwrap() + 2,
        "inside the seat: its own bytes"
    );
    model.set_selection(Selection::caret(1));
    let after = source.find("After").unwrap();
    model.hold(NoteByte::new(inner + 2), NoteByte::new(after + 2));
    model.end_hold(None);
    assert_eq!(
        model.selection().unwrap().range(),
        source.find("**").unwrap()..after + 2,
        "past the seat: the pair whole"
    );
}
