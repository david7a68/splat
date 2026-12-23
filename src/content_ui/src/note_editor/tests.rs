use super::history::{BodyRevision, path};
use super::markdown_keys::{
    MarkdownKey::{self, *},
    Proposal,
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
        // Only the open block changes. A blank line can go in above its own line.
        let (new, line) = (self.words.as_str(), line_start(&old, seat.start));
        assert!(new.starts_with(&old[..line]) && new.ends_with(&old[seat.end..]));
        let own = new[line..].trim_start_matches('\n');
        assert!(own.starts_with(&old[line..seat.start]), "its mark stays");
    }

    pub fn type_words(&mut self, words: &str) {
        self.put(self.model.display().unwrap().selection.range(), words);
    }

    pub fn follow(&mut self) {
        let snapshot = self.words.snapshot();
        let changes = path(&snapshot, self.at, Some(snapshot.revision)).unwrap();
        self.model.follow(&snapshot.words, &changes);
        self.at = snapshot.revision;
    }

    pub fn step(&mut self, undo: bool) -> bool {
        let done = self.words.step(undo);
        self.follow();
        done
    }

    fn state(&self) -> (String, Option<Selection>) {
        (self.words.to_string(), self.model.selection())
    }

    /// One Undo gives back the words and the selection exactly, and Redo the words after them.
    fn goes_back_to(&mut self, before: &(String, Option<Selection>)) {
        let now = self.words.to_string();
        assert!(self.step(true));
        assert_eq!(&self.state(), before);
        assert!(self.step(false));
        assert_eq!(self.words.as_str(), now);
    }
}

/// The letters that a note shows, without marks, numbers of items and blanks, each with the number
/// of items around it.
fn letters(words: &str) -> Vec<(char, usize)> {
    let (mut letters, mut depth) = (Vec::new(), 0);
    for (event, _) in parse(words) {
        match event {
            Event::Start(Tag::Item) => depth += 1,
            Event::End(TagEnd::Item) => depth -= 1,
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                let own = text.chars().filter(|c| c.is_alphanumeric());
                letters.extend(own.map(|c| (c, depth)));
            }
            _ => {}
        }
    }
    letters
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
    // `¦` parts the segments.
    for (source, kinds) in [
        (
            "\n¦# Title¦¦Words on\ntwo lines.¦\n¦- a¦- [ ] b\n  more of b¦  - c¦- loose¦¦  second¦¦> q\n> r¦>¦> s",
            &[
                Blank,
                Heading(1),
                Blank,
                Paragraph,
                Blank,
                Item,
                Item,
                Item,
                Item,
                Blank,
                Paragraph,
                Blank,
                Paragraph,
                Blank,
                Paragraph,
            ][..],
        ),
        (
            "| a |\n| - |\n| 1 |¦```\ncode\n\nmore\n```¦---¦<!-- note -->¦last¦",
            &[Table, Code, Rule, Html, Paragraph, Blank],
        ),
        (
            "Words.¦¦> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14¦¦<!-- splat:rolls d20 -->¦last",
            &[Paragraph, Blank, Managed, Blank, Managed, Paragraph],
        ),
        // A line of quote marks is blank only in a quote and in no other block.
        (
            "Lazy\n    >¦¦    >\n    x¦¦> > a¦> >¦> > b",
            &[Paragraph, Blank, Code, Blank, Paragraph, Blank, Paragraph],
        ),
        (
            "- Alder\n      >\n  reed¦- Fir¦\n>¦> Ash",
            &[Item, Item, Blank, Paragraph],
        ),
        ("", &[Blank]),
    ] {
        let texts: Vec<_> = source.split('¦').collect();
        let source = texts.join("\n");
        let found = segments_with(&source, Some(managed));
        let found = found
            .iter()
            .map(|part| (&source[part.text.clone()], part.kind));
        assert!(
            found.eq(texts.into_iter().zip(kinds.iter().copied())),
            "{source}"
        );
    }
    // An empty item keeps its mark. An item that starts with another block opens as source.
    let source = "-\n- # h\n- > q\n- [ ]\n- - a\n> - q\n1.  one\n- [x] \n- a\n\t- tab";
    let marks = segments(source).into_iter();
    let marks: Vec<_> = marks
        .map(|part| part.mark.map_or("", |mark| &source[mark]))
        .collect();
    let expected = ["-", "", "", "- [ ]", "", "- ", "1.  ", "- [x] ", "- ", "- "];
    assert_eq!(marks, expected);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Any moves, edits and writes, with any numbers: the view caches the draft, its selection
    /// is a place in the words, and Undo goes back to the first words through states that the DM
    /// saw. No `\r` gets in. A mark over words, Backspace at a mark and Tab on a new item change no
    /// letter, and one Undo takes each back.
    #[test]
    fn any_steps_keep_the_words_and_undo_them(
        source in note(),
        literal in any::<bool>(),
        steps in prop::collection::vec((0..13usize, any::<usize>(), any::<usize>(), any::<bool>()), 1..30),
    ) {
        let mut doc = Doc::new(&source);
        if literal {
            doc.model.toggle_source();
        }
        let mut first = doc.words.to_string();
        let mut seen = vec![first.clone()];
        for ((kind, a, b, flag), own) in steps.into_iter().zip('А'..) {
            let words = doc.words.to_string();
            let kept = doc.model.stamp(());
            prop_assert!(doc.model.clone().unbracket().is_none(), "no first bracket waits");
            let plain = |words: &str| words.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            let shown = |words: &str| letters(words).iter().map(|(c, _)| *c).collect::<String>();
            let reader = |words: &str, made: &Proposal| {
                let mut new = words.to_owned();
                new.replace_range(made.edit.range.clone(), &made.edit.text);
                shown(&new) == shown(words)
            };
            let items: Vec<_> = segments(&words).into_iter().filter(|part| part.mark.is_some()).collect();
            let item = items.get(a % items.len().max(1));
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
                8 => {
                    let at = boundary(&words, a);
                    let line = line_start(&words, at)..line_end(&words, at);
                    let [from, to] = [b, b / 97].map(|pick| line.start + boundary(&words[line.clone()], pick));
                    doc.model.set_selection(select(from.min(to)..from.max(to), flag));
                    let chosen = |model: &NoteModel| {
                        let view = model.display().unwrap();
                        plain(&view.text[view.selection.range()])
                    };
                    let (before, selected, steps) = (doc.state(), chosen(&doc.model), doc.words.steps());
                    let mark = ["*", "_", "`", "~", "\"", "(", "["][a % 7];
                    if let Some(edit) = doc.model.surround(mark).flatten() {
                        doc.hand(edit);
                        prop_assert_eq!(plain(doc.words.as_str()), plain(&words));
                        prop_assert_eq!(chosen(&doc.model), selected, "{} over {:?}", mark, before);
                        if let Some(edit) = doc.model.unbracket() {
                            doc.hand(edit);
                            prop_assert_eq!((doc.state(), doc.words.steps()), (before, steps));
                        } else {
                            doc.goes_back_to(&before);
                        }
                    } else {
                        prop_assert_eq!(doc.state(), before);
                    }
                }
                9 => {
                    let mark = item.and_then(|item| item.mark.clone());
                    doc.model.set_selection(doc.model.caret(mark.map_or(0, |mark| mark.end)));
                    if let Some(item) = item.filter(|_| doc.model.at_mark()) {
                        let before = doc.state();
                        if let Some(edit) = doc.model.markdown_key(Unmark, reader).flatten() {
                            doc.hand(edit);
                            doc.goes_back_to(&before);
                        } else {
                            // Rows under the item can become a table, which hides a cell too many.
                            let rows = words[item.text.start..].contains('|');
                            prop_assert!(rows, "Backspace does nothing at {:?}", before);
                        }
                    }
                }
                10 => {
                    doc.model.set_selection(doc.model.caret(item.map_or(0, |item| item.text.end)));
                    if let Some(edit) = doc.model.markdown_key(Enter, reader).flatten() {
                        doc.hand(edit);
                        let before = doc.state();
                        seen.push(before.0.clone());
                        // The Reader takes no empty item one level in.
                        let made = doc.model.markdown_key(Nest, |words, made| words != before.0 && reader(words, made));
                        if made.is_some() {
                            let put = if flag { format!("{own}{own}\n- {own}") } else { own.to_string() };
                            let taken = doc.model.take_display(&put, Selection::caret(put.len()), None);
                            let Taken::Edited(edit) = taken else { panic!("the words are not taken") };
                            doc.hand(edit);
                            // The new item can take in the paragraph under it, and nothing above it.
                            let (mut all, old) = (letters(doc.words.as_str()), letters(&before.0));
                            let first = all.iter().position(|(c, _)| *c == own).unwrap();
                            let new: Vec<_> = all.extract_if(.., |(c, _)| *c == own).collect();
                            prop_assert_eq!(&all[..first], &old[..first]);
                            prop_assert_eq!(shown(doc.words.as_str()).replace(own, ""), shown(&before.0));
                            prop_assert!(new[0].1 > 1 && new.iter().all(|(_, depth)| *depth == new[0].1), "{:?}", new);
                            doc.goes_back_to(&before);
                        }
                    }
                }
                11 => {
                    let key = [Enter, Strong, Emphasis, Nest, Unnest][a % 5];
                    let before = doc.state();
                    if let Some(edit) = doc.model.markdown_key(key, |_, _| true).flatten() {
                        doc.hand(edit);
                        doc.goes_back_to(&before);
                    }
                    doc.model.end_nested();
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
            let parts = segments(text);
            let parts: Vec<_> = parts.iter().map(|part| &text[part.text.clone()]).collect();
            prop_assert_eq!(parts.join("\n"), text);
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
    // A link whose file could not be made goes again, and Redo stays.
    let ferry = doc.words.to_string();
    let link = doc.model.pick(9..9, "[[Oak]]", LinkEdit::Insert).unwrap();
    let cancel = LinkEdit::Cancel(link.before);
    doc.hand(link);
    let gone = doc.model.pick(9..16, "", cancel).unwrap();
    doc.hand(gone);
    assert!(doc.words.as_str() == ferry && doc.step(false));
    assert_eq!(doc.words.as_str(), "Roadabcd\ng.\n\nWolves.\n");
    assert!(doc.step(true));
    doc.type_words("h");
    assert!(!doc.step(false), "a new edit ends Redo");

    // A formatting key waits for the words, which are one step with their marks.
    let before = (doc.words.to_string(), doc.model.selection());
    let made = doc.model.markdown_key(MarkdownKey::Strong, |_, _| true);
    assert!(made.is_some_and(|edit| edit.is_none()));
    for key in ["F", "é", " ", "e"] {
        doc.type_words(key);
    }
    assert_eq!(doc.words.as_str(), before.0.replace("h.", "h**Fé e**."));
    assert!(doc.step(true));
    assert_eq!((doc.words.to_string(), doc.model.selection()), before);

    // Words that start as a mark does leave the list with all their letters.
    let mut listed = Doc::new("- Ash\n");
    listed.model.set_selection(Selection::caret(6));
    listed.type_words("-");
    listed.type_words("5");
    assert_eq!(listed.words.as_str(), "- Ash\n\n-5");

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
    // A step takes a word after 79 bytes, and never more than 128 bytes.
    let words = "a".repeat(79);
    let keys = vec!["é"; 65];
    for (typed, first) in [
        (vec![&*words, " y"], 81),
        (vec![&*words, "b", " y"], 80),
        (keys, 128),
    ] {
        let mut doc = Doc::new("");
        doc.model.open();
        typed.iter().for_each(|key| doc.type_words(key));
        while doc.words.steps().0 > 1 {
            doc.step(true);
        }
        assert_eq!(doc.words.as_str().len(), first);
    }
}

fn hits(source: &str, word: &str) -> Vec<Range<usize>> {
    let found = source.match_indices(word);
    found.map(|(at, _)| at..at + word.len()).collect()
}

/// Replace `word` where it stands in `source`, and give the new words with the counts kept.
fn replaced(source: &str, literal: bool, word: &str, with: &str) -> (String, usize, usize) {
    let mut doc = Doc::new(source);
    doc.model.set_selection(select(0..source.len(), false));
    if literal {
        doc.model.toggle_source();
    }
    let hits = hits(source, word);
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
    let boat = "The **last boat** left";
    for (source, word, with, new) in [
        ("[Gate](path)", "Gate", "A]", "[Gate](path)"),
        ("[Gate](path) on", "Gate", "", " on"),
        (boat, "last ", "", "The **boat** left"),
        (boat, "last", "", boat),
        (boat, "last boat", "*", boat),
        (boat, "last boat", "", "The  left"),
        ("**MaraMara**", "Mara", "", ""),
    ] {
        assert_eq!(replaced(source, false, word, with).0, new);
    }
    let links = "[](/Jon) ![](Jon.png) <Jon@example.org> [[Jon]]";
    assert_eq!(replaced(links, false, "Jon", "Sam").0, links);
    let new = links.replace("Jon", "Sam").replace("[[Sam", "[[Jon");
    assert_eq!(replaced(links, true, "Jon", "Sam").0, new);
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
    let rule = |words: &str| words.find("Start").unwrap()..words.find("\nBelow").unwrap();
    let rule = PartRule::Bounded(std::rc::Rc::new(rule));
    let mut section = NoteModel::new(body).with_part(rule);
    section.toggle_source();
    section.replace_matches(&hits(body, "Jon"), "Sam", |_, _| true);
    assert_eq!(section.source(), body.replace("Jon.md", "Sam.md"));
}

#[test]
fn the_seat_widens_and_settles() {
    let mut model = NoteModel::new("One.\n\nTwo.\n- [ ] Feed\n");
    let open = |model: &NoteModel| model.view().unwrap().text.to_owned();
    assert!(!model.widen(Toward::Start), "nothing is open");
    model.open();
    assert!(model.widen(Toward::End) && open(&model) == "One.\n");
    model.settle();
    assert!(model.widen_to_words(Toward::End) && open(&model) == "One.\n\nTwo.");
    assert!(!model.widen(Toward::Start));
    // An item opens at its words, and widens by its mark first.
    model.set_selection(Selection::caret(17));
    assert_eq!(
        (&*open(&model), model.seat_kind()),
        ("Feed", Some(BlockKind::Item))
    );
    assert!(model.widen_by_mark() && !model.widen_by_mark() && open(&model) == "- [ ] Feed");
    assert!(model.widen(Toward::Start) && open(&model) == "Two.\n- [ ] Feed");
    model.settle();
    assert_eq!(open(&model), "Feed");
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
        let again = new.replace("The", "Then the");
        doc.words.own_words(&new, None);
        // Words from the file move it too.
        doc.words.loaded(&again);
        doc.follow();
        let selection = doc.model.selection().unwrap();
        assert_eq!(&again[selection.range()], now);
        assert_eq!(selection.reversed(), !now.is_empty());
    }
    // Only the heading is the same line. The blank lines below it are no place to go to.
    let mut doc = Doc::new("## Recap\n\n## Plan\n\n## What happened\n\n");
    doc.model.move_to_edge(Toward::End);
    let new = "## What happened\n\nBells rang.\n\nGulls came.\n\nWait.";
    doc.words.own_words(new, None);
    doc.follow();
    let caret = doc.model.selection().unwrap().head.get();
    assert_eq!(&new[..caret], "## What happened\n\n");
}

#[test]
fn a_hold_keeps_the_seat_until_it_ends() {
    let source = "One two.\n\nThree four.\n\nFive [the ford](ford.md) now.\n";
    let at = |words: &str| source.find(words).unwrap();
    let (three, five, now) = (at("Three"), at("Five"), at(" now"));
    let mut model = NoteModel::new(source);
    model.set_selection(Selection::caret(4));
    let seat = model.seat();
    model.hold(NoteByte(4), NoteByte(five + 2));
    assert_eq!((model.holding(), model.seat()), (true, seat));
    assert_eq!(model.drawn_selection().first(), Some(&(8..five + 2)));
    let moved = model.take_display("One two.", Selection::caret(2), None);
    assert_eq!((moved, model.holding()), (Taken::Moved, false));
    model.set_selection(Selection::caret(three + 1));
    model.hold(NoteByte(five + 1), NoteByte(1));
    assert_eq!(model.drawn_selection(), [1..three, three + 11..five + 1]);
    // From rest or another block a drag takes a link whole. In the open block or in Source it
    // keeps its exact bytes.
    let label = at("the ford") + 2;
    for (seat, literal, anchor, head, taken) in [
        (Some(three), false, five + 1, 1, 1..five + 1),
        (Some(five), false, label, five, five..label),
        (None, false, now, label, at("[the")..now),
        (None, true, now, label, label..now),
    ] {
        let mut model = NoteModel::new(source);
        if literal {
            model.toggle_source();
        }
        if let Some(seat) = seat {
            model.set_selection(Selection::caret(seat));
        }
        model.hold(NoteByte(anchor), NoteByte(head));
        model.end_hold(None);
        assert_eq!(model.selection(), Some(select(taken, true)));
    }
}
