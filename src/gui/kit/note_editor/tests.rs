//! The note editor against the plain source editor, on one invented note with every kind of
//! block.
use super::{NoteEditor, NoteHandle, NoteRead, SET_VALUES};
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::kit::{EditorHandle, TextEditor};
use crate::gui::theme::Type;
use gpui::{Focusable as _, IntoElement, ParentElement, Styled, div, px};
use splat_content_ui::note_editor::{BlockKind, segments};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

/// The fixture note (invented words): a title, section headings, paragraphs with strong and
/// italic words and both kinds of link, a task list with a nested item, a quote, a table, a
/// code fence, a rule, a `splat:` mark, an embed, runs of blank lines and a paragraph long
/// enough to wrap.
const NOTE: &str = "# The Ashford Road

## Tonight

The party left **Brindle Hollow** at dawn and took the *old* road east, toward [the ford](https://example.com/ford) and [[Mara Quill]].

- [ ] Pay the ferryman
- [x] Feed the horses
  - Oats from the mill

  Water them at noon.

> The river is high this week.

| Name | HP |
| --- | --- |
| Wolf | 11 |

```
let toll = 3;
```

---

<!-- splat:check journey=j-1 at=12 sum=9f3a -->
![[Other note#Heading]]



## Later

A long paragraph that keeps going so that it wraps over several rows in the editor: the road bends past the mill, the old watchtower, the three standing stones and the inn where the cook keeps a ledger of every traveller who ever paid in silver.
Short line.

The end of the night.
";

thread_local! {
    /// The note editor's width in `show` (the wrap sweep changes it).
    static NOTE_WIDTH: Cell<f32> = const { Cell::new(520.0) };
}

/// F1: where the lines of the paragraph `segment` of `words` start, drawn by the Reader and open
/// in the text area, at the note's present width. Drawn: a press on the first glyph of each drawn
/// line gives that line's first byte. Open: a byte whose line top is below the byte before's
/// starts a line. `mark` is the paragraph's first words, to find it drawn. An error names the
/// two lists when they differ.
pub(crate) fn wrap_breaks(
    shell: &mut Shell,
    note: &NoteHandle,
    words: &str,
    segment: Range<usize>,
    mark: &str,
) -> Result<(), String> {
    let line = Type::Prose.line();
    let away = if segment.start == 0 { words.len() } else { 0 };
    let close = |shell: &mut Shell| {
        let note = note.clone();
        shell.update(move |_, window, cx| note.set_caret(away, window, cx));
    };
    close(shell);
    let bounds = shell
        .texts()
        .into_iter()
        .find(|(drawn, _)| drawn.starts_with(mark))
        .map(|(_, bounds)| bounds)
        .ok_or_else(|| format!("{mark:?} is not drawn"))?;
    let lines = (f32::from(bounds.size.height) / f32::from(line)).round() as usize;
    let mut drawn = Vec::new();
    for row in 0..lines {
        close(shell);
        shell.click_at(gpui::point(
            bounds.left() + px(1.0),
            bounds.top() + line * (row as f32 + 0.5),
        ));
        let note = note.clone();
        drawn.push(shell.update(move |_, _, cx| note.caret(cx)));
    }
    let (open_note, start) = (note.clone(), segment.start);
    shell.update(move |_, window, cx| open_note.set_caret(start, window, cx));
    let (open_note, text) = (note.clone(), words.to_owned());
    let tops: Vec<(usize, f32)> = shell.update(move |_, _, cx| {
        segment
            .clone()
            .filter(|at| text.is_char_boundary(*at))
            .filter_map(|at| Some((at, f32::from(open_note.bounds_at(at, cx)?.top()))))
            .collect()
    });
    let mut open = vec![start];
    for pair in tops.windows(2) {
        if pair[1].1 > pair[0].1 + 1.0 {
            open.push(pair[1].0);
        }
    }
    if drawn == open {
        Ok(())
    } else {
        Err(format!("drawn lines start at {drawn:?}, open at {open:?}"))
    }
}

/// The widths of a wrap sweep: 32 widths from 300 px in steps of 17.3 px (no glyph's multiple),
/// across the page's note column and the Notes panel.
pub(crate) fn sweep_widths() -> Vec<f32> {
    (0..32).map(|step| 300.0 + 17.3 * step as f32).collect()
}

/// The three forms of the fixture: as written, with `\r\n`, and with no last newline.
fn forms() -> [String; 3] {
    [
        NOTE.to_owned(),
        NOTE.replace('\n', "\r\n"),
        NOTE.trim_end_matches('\n').to_owned(),
    ]
}

/// The note editor and the plain source editor, side by side, each with the words its
/// `on_change` last gave.
struct Pair {
    note: NoteHandle,
    plain: EditorHandle,
    note_words: Rc<RefCell<String>>,
    plain_words: Rc<RefCell<String>>,
    changes: Rc<Cell<usize>>,
    /// The note's load (its draft's generation): `reset` makes a new one.
    load: Rc<Cell<u64>>,
}

fn show(shell: &mut Shell, words: &str) -> Pair {
    let kept: Rc<RefCell<Option<(NoteHandle, EditorHandle)>>> = Rc::default();
    let note_words = Rc::new(RefCell::new(words.to_owned()));
    let plain_words = Rc::new(RefCell::new(words.to_owned()));
    let changes = Rc::new(Cell::new(0));
    let load = Rc::new(Cell::new(1));
    let (draw_kept, draw_note, draw_plain, draw_changes, draw_load) = (
        kept.clone(),
        note_words.clone(),
        plain_words.clone(),
        changes.clone(),
        load.clone(),
    );
    shell.update(move |root, _, cx| {
        let (kept, note_words, plain_words, changes, load) = (
            draw_kept.clone(),
            draw_note.clone(),
            draw_plain.clone(),
            draw_changes.clone(),
            draw_load.clone(),
        );
        root.pages.reader.preview = Some(Rc::new(move |_, window, cx| {
            let (note, plain) = kept
                .borrow_mut()
                .get_or_insert_with(|| {
                    (
                        NoteHandle::new("", window, cx),
                        EditorHandle::new("", window, cx),
                    )
                })
                .clone();
            let (typed_note, typed_plain, counted) =
                (note_words.clone(), plain_words.clone(), changes.clone());
            // The plain editor under the note, so the note keeps the width it is given.
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div().w(px(NOTE_WIDTH.with(Cell::get))).h(px(560.0)).child(
                        NoteEditor::new("note-editor", note_words.borrow().clone())
                            .handle(&note)
                            .name("Note editor")
                            .fill()
                            .load(load.get())
                            .on_change(move |now: &NoteRead, _, _| {
                                counted.set(counted.get() + 1);
                                *typed_note.borrow_mut() = now.words.to_string();
                            }),
                    ),
                )
                .child(
                    div().w(px(520.0)).h(px(200.0)).child(
                        TextEditor::new("plain-editor", plain_words.borrow().clone())
                            .handle(&plain)
                            .name("Plain editor")
                            .markdown_source()
                            .fill()
                            .on_change(move |now: &str, _, _| {
                                *typed_plain.borrow_mut() = now.to_owned();
                            }),
                    ),
                )
                .into_any_element()
        }));
        cx.notify();
    });
    let (note, plain) = kept.borrow().clone().expect("the handles");
    Pair {
        note,
        plain,
        note_words,
        plain_words,
        changes,
        load,
    }
}

/// Which editor a key script runs on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Which {
    Note,
    Plain,
}

impl Pair {
    /// Both editors hold `words` (words from elsewhere: no history), the caret at `selection`,
    /// and `which` has the keyboard.
    fn reset(
        &self,
        shell: &mut Shell,
        which: Which,
        words: &str,
        selection: Range<usize>,
        reversed: bool,
    ) {
        self.other_words(shell, words);
        *self.plain_words.borrow_mut() = words.to_owned();
        let (note, plain, words) = (self.note.clone(), self.plain.clone(), words.to_owned());
        shell.update(move |_, window, cx| {
            plain.show_other_words(words, window, cx);
            match which {
                Which::Note => {
                    note.select_with_direction(selection, reversed, window, cx);
                    note.focus(window, cx);
                }
                Which::Plain => {
                    plain.select_with_direction(selection, reversed, cx);
                    plain.focus(window, cx);
                }
            }
        });
    }

    /// Words from elsewhere in the note: a new load (no history), as a reload gives them.
    fn other_words(&self, shell: &mut Shell, words: &str) {
        *self.note_words.borrow_mut() = words.to_owned();
        let load = self.load.get() + 1;
        self.load.set(load);
        let (note, words) = (self.note.clone(), words.to_owned());
        shell.update(move |_, window, cx| note.follow(words, load, window, cx));
    }

    /// The words and the selection (bytes of the whole note, the caret's side) of `which`.
    fn state(&self, shell: &mut Shell, which: Which) -> (String, Range<usize>, bool) {
        let (note, plain) = (self.note.clone(), self.plain.clone());
        shell.update(move |_, _, cx| match which {
            Which::Note => {
                let read = note.read(cx);
                (read.words.to_string(), read.selection, read.reversed)
            }
            Which::Plain => {
                let (range, reversed) = plain.selected(cx);
                (plain.words(cx).to_string(), range, reversed)
            }
        })
    }

    /// The note editor's words agree everywhere: the text area with the model, the caller's copy
    /// with the model, and the seat is the one the selection derives.
    fn consistent(&self, shell: &mut Shell, what: &str) {
        let note = self.note.clone();
        let (source, seat, derived, live) = shell.update(move |_, _, cx| {
            let model = note.model(cx, |model| {
                (
                    model.source().to_owned(),
                    model.seat(),
                    model.selection().map(|selection| {
                        splat_content_ui::note_editor::seat(model.source(), selection)
                    }),
                )
            });
            // The whole note with the text area's words in the seat's place.
            let text = note.input(cx).read(cx).value().to_string();
            let live = match model.1 {
                Some(seat) => format!(
                    "{}{text}{}",
                    &model.0[..seat.start().get()],
                    &model.0[seat.end().get()..]
                ),
                None => model.0.clone(),
            };
            (model.0, model.1, model.2, live)
        });
        assert_eq!(live, source, "{what}: the text area holds the seat's bytes");
        assert_eq!(seat, derived, "{what}: the seat is the derived one");
        assert_eq!(
            *self.note_words.borrow(),
            source,
            "{what}: on_change gave the words"
        );
    }

    /// The open block's source, as the note editor's text area shows it.
    fn open_text(&self, shell: &mut Shell) -> String {
        let note = self.note.clone();
        shell.update(move |_, _, cx| note.model(cx, |model| model.view().unwrap().text.to_owned()))
    }

    /// Run `keys` (with `typed` words between, as `type_text` gives them) on both editors from
    /// the same start, and compare the words and the selection after every step.
    fn same_keys(&self, shell: &mut Shell, words: &str, start: Range<usize>, steps: &[Step]) {
        let mut seen: Vec<Vec<(String, Range<usize>, bool)>> = Vec::new();
        for which in [Which::Plain, Which::Note] {
            self.reset(shell, which, words, start.clone(), false);
            let mut states = Vec::new();
            for step in steps {
                match step {
                    Step::Keys(keys) => shell.press(keys),
                    Step::Type(words) => shell.type_text(words),
                    Step::Insert(words) => shell.insert_text(words),
                }
                states.push(self.state(shell, which));
                if which == Which::Note {
                    self.consistent(shell, &format!("{step:?} from {start:?}"));
                }
            }
            seen.push(states);
        }
        for (n, (plain, note)) in seen[0].iter().zip(&seen[1]).enumerate() {
            assert_eq!(
                note, plain,
                "after {:?} (step {n}) from {start:?}: the note editor and the plain editor agree",
                steps[n]
            );
        }
    }
}

#[derive(Clone, Debug)]
enum Step {
    Keys(&'static str),
    Type(&'static str),
    Insert(&'static str),
}

/// K1: with the caret in a block, that block's source is in the text area and every other
/// block is drawn by the Reader; at rest nothing is open.
#[test]
fn the_block_with_the_caret_shows_its_source() {
    let mut shell = Shell::new("gpui-note-editor-seat", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    let note = pair.note.clone();
    assert!(
        shell.update(move |_, _, cx| note.model(cx, |model| model.view().is_none())),
        "a new note is at rest"
    );
    let words = |shell: &mut Shell| -> Vec<String> {
        shell.texts().into_iter().map(|(words, _)| words).collect()
    };
    let drawn_left = drawn(&mut shell, "The party left").left();
    let at = NOTE.find("The party left").unwrap() + 4;
    pair.reset(&mut shell, Which::Note, NOTE, at..at, false);
    let note = pair.note.clone();
    let (text, seat) = shell.update(move |_, _, cx| {
        note.model(cx, |model| {
            (
                model.view().unwrap().text.to_owned(),
                model.seat().unwrap().range(),
            )
        })
    });
    assert!(
        text.starts_with("The party left **Brindle"),
        "the paragraph's source"
    );
    assert_eq!(text, NOTE[seat].to_owned());
    let drawn = words(&mut shell);
    assert!(
        !drawn.iter().any(|w| w.contains("The party left")),
        "the open paragraph is not drawn: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|w| w.contains("Pay the ferryman")),
        "the list is drawn"
    );
    pair.consistent(&mut shell, "the caret in a paragraph");
    // One document: the open paragraph's words start at the left edge where the Reader drew
    // them at rest.
    let note = pair.note.clone();
    let start = NOTE.find("The party left").unwrap();
    let open_left = shell
        .update(move |_, _, cx| note.bounds_at(start, cx))
        .expect("the open paragraph")
        .left();
    assert!(
        (f32::from(open_left) - f32::from(drawn_left)).abs() <= 1.0,
        "the open words start where the drawn ones did: {open_left:?} and {drawn_left:?}"
    );
}

/// At rest: the frame's focus (Tab) opens the note at byte 0 and gives the text area the
/// keyboard; a press on a drawn word opens its block at the pressed byte; a press on a task
/// box changes one byte and moves no caret.
#[test]
fn a_note_at_rest_opens_on_focus_or_a_press() {
    let mut shell = Shell::new("gpui-note-editor-rest", Seed::Campaign);
    // A8: an empty note at rest shows one muted line; a press opens it at 0, and typing starts.
    let pair = show(&mut shell, "");
    let line = drawn(&mut shell, "Nothing written yet.");
    shell.click_at(line.center());
    shell.type_text("Hi");
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        "Hi",
        "typing started at once"
    );
    // A1: a press on a drawn word at rest opens its block with the caret there.
    let pair = show(&mut shell, NOTE);
    let quote = NOTE.find("> The river").unwrap();
    let word = drawn(&mut shell, "The river is high");
    shell.click_at(gpui::point(word.left() + px(30.0), word.center().y));
    let caret = pair.state(&mut shell, Which::Note).1.end;
    assert!(
        (quote + 2..quote + 12).contains(&caret),
        "at rest, the caret at the pressed word: {caret}"
    );
    let pair = show(&mut shell, NOTE);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| {
        let focus = note.0.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    let note = pair.note.clone();
    let (selection, text_area) = shell.update(move |_, window, cx| {
        let state = note.0.read(cx);
        (
            state.note.read().selection().map(|selection| selection.range()),
            state.note.input().read(cx).focus_handle(cx).is_focused(window),
        )
    });
    assert_eq!(selection, Some(0..0), "open at 0");
    assert!(text_area, "the text area has the keyboard");
    // A press on a drawn word.
    let word = drawn(&mut shell, "The river is high");
    shell.click_at(gpui::point(word.left() + px(30.0), word.center().y));
    let note = pair.note.clone();
    let (caret, open) = shell.update(move |_, _, cx| {
        (
            note.caret(cx),
            note.model(cx, |model| model.view().unwrap().text.to_owned()),
        )
    });
    assert_eq!(
        open, "> The river is high this week.",
        "the pressed block opened"
    );
    let quote = NOTE.find("> The river").unwrap();
    assert!(
        (quote + 2..quote + 12).contains(&caret),
        "the caret at the pressed word: {caret}"
    );
    // A press on a task box.
    let changes = pair.changes.get();
    let tasks = shell.bounds("Open").expect("the open task box");
    shell.click_at(tasks.center());
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        NOTE.replacen("- [ ] Pay", "- [x] Pay", 1),
        "the box changed one byte"
    );
    assert_eq!(pair.changes.get(), changes + 1, "the caller heard of it");
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        caret..caret,
        "the caret stayed"
    );
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    // A2: a drag from a drawn word selects from the pressed character, inside the block it
    // opened; past the block's end it stops there.
    let feed = NOTE.find("Feed").unwrap();
    let item = feed - 6..NOTE.find("horses").unwrap() + "horses".len();
    let word = drawn(&mut shell, "Feed the horses");
    let start = gpui::point(word.left() + px(2.0), word.center().y);
    shell.mouse(Down, start, none);
    shell.mouse(Move, gpui::point(start.x + px(60.0), start.y), none);
    let (_, selection, _) = pair.state(&mut shell, Which::Note);
    assert!(
        selection.start >= item.start && selection.end <= item.end && !selection.is_empty(),
        "a drag selected inside the item: {selection:?}"
    );
    let far = gpui::point(start.x, start.y + px(300.0));
    shell.mouse(Move, far, none);
    shell.mouse(Up, far, none);
    let (_, selection, _) = pair.state(&mut shell, Which::Note);
    assert_eq!(
        selection.end, item.end,
        "the drag stopped at the block's end"
    );
    // A3: a second press at the same place selects the word of the first press's byte, a third
    // that byte's line.
    let word = drawn(&mut shell, "The party left");
    // On the first line, clear of the links on the second.
    let at = gpui::point(
        word.left() + px(70.0),
        word.top() + Type::Prose.line() / 2.0,
    );
    shell.click_at_count(at, 1);
    let pressed = pair.state(&mut shell, Which::Note).1.start;
    shell.click_at_count(at, 2);
    let (_, selection, _) = pair.state(&mut shell, Which::Note);
    assert!(
        selection.contains(&pressed) || selection.end == pressed,
        "the word of the pressed byte {pressed}: {selection:?}"
    );
    assert!(
        NOTE[selection.clone()].chars().all(char::is_alphanumeric) && !selection.is_empty(),
        "one word: {:?}",
        &NOTE[selection.clone()]
    );
    shell.click_at_count(at, 3);
    let paragraph = NOTE.find("The party left").unwrap();
    let line_end = paragraph + NOTE[paragraph..].find('\n').unwrap();
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        paragraph..line_end,
        "the pressed line"
    );
    // A4: Shift+press on a drawn word extends the selection to it and opens the blocks between.
    let anchor = pair.state(&mut shell, Which::Note).1.start;
    let word = drawn(&mut shell, "Oats from");
    shell.click_at_with(
        gpui::point(word.left() + px(2.0), word.center().y),
        gpui::Modifiers::shift(),
    );
    let (_, selection, _) = pair.state(&mut shell, Which::Note);
    assert_eq!(selection.start, anchor, "Shift kept the anchor");
    assert!(
        selection.end >= NOTE.find("Oats").unwrap(),
        "and reached the pressed word: {selection:?}"
    );
    // A5: a press in the room below the last block puts the caret at the note's end.
    let short = "# Road\n\nWolves at dusk.\n";
    let pair = show(&mut shell, short);
    let frame = shell.bounds("Note editor").expect("the frame");
    shell.click_at(gpui::point(frame.center().x, frame.bottom() - px(8.0)));
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        short.len()..short.len(),
        "the caret at the end"
    );
    // R2: a press's record holds only for the words it was made on: after words from elsewhere,
    // a third press does nothing to them (and no byte of the old words is used).
    let pair = show(&mut shell, "Ravens roam");
    let line = drawn(&mut shell, "Ravens roam");
    let position = gpui::point(line.left() + px(50.0), line.center().y);
    shell.click_at_count(position, 1);
    assert!(pair.state(&mut shell, Which::Note).1.start > 1);
    shell.click_at_count(position, 2);
    pair.other_words(&mut shell, "A");
    shell.click_at_count(position, 3);
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        "A",
        "the third press used no old byte"
    );
    // R3: one selection. A press with Alt (the key that adds a caret) places one caret, and a
    // letter typed then goes in once.
    let pair = show(&mut shell, "Raven Lark");
    pair.reset(&mut shell, Which::Note, "Raven Lark", 0..0, false);
    let note = pair.note.clone();
    let at = shell
        .update(move |_, _, cx| note.bounds_at(6, cx))
        .expect("the letter");
    shell.click_at_with(
        at.center(),
        gpui::Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    shell.type_text("Q");
    assert_eq!(
        pair.note_words.borrow().matches('Q').count(),
        1,
        "one letter, one place"
    );
    // R3: a control inside a drawn block keeps its own keys: Undo in a typed roll field undoes
    // the field, not the note.
    let words = "Raven\n\n<!-- splat:rolls key=river dice=1d6 -->\n\n| d6 | Result |\n| --- | --- |\n| 1-6 | Field |\n";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 5..5, false);
    shell.type_text("s");
    shell.click("Typed roll for River");
    shell.type_text("3");
    shell.press("ctrl-z");
    assert_eq!(
        *pair.note_words.borrow(),
        words.replacen("Raven", "Ravens", 1),
        "Undo in the roll field left the note as it was"
    );
}

/// Where the Reader drew words that hold `words`.
fn drawn(shell: &mut Shell, words: &str) -> gpui::Bounds<gpui::Pixels> {
    shell
        .texts()
        .into_iter()
        .find(|(drawn, _)| drawn.contains(words))
        .map(|(_, bounds)| bounds)
        .unwrap_or_else(|| panic!("{words:?} is drawn"))
}

/// K2 and K5: the same keys give the same words and selection as the plain source editor.
#[test]
fn the_same_keys_give_the_same_result_as_the_plain_editor() {
    use Step::{Insert, Keys, Type};
    let mut shell = Shell::new("gpui-note-editor-keys", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    // Across every block edge, on all three forms of the fixture (`\r\n` and no last newline
    // too): Left and Right, Backspace at a start and Delete at an end, the Shift and word forms.
    for form in forms() {
        let form = form.as_str();
        let segments = segments(form);
        for pair_of in segments.windows(2) {
            let (end, start) = (pair_of[0].text.end, pair_of[1].text.start);
            pair.same_keys(
                &mut shell,
                form,
                start..start,
                &[Keys("left"), Keys("right"), Keys("right")],
            );
            pair.same_keys(
                &mut shell,
                form,
                end..end,
                &[Keys("right"), Keys("left"), Keys("left")],
            );
            pair.same_keys(&mut shell, form, start..start, &[Keys("backspace")]);
            pair.same_keys(&mut shell, form, end..end, &[Keys("delete")]);
            pair.same_keys(
                &mut shell,
                form,
                start..start,
                &[Keys("shift-left"), Keys("shift-left"), Keys("shift-right")],
            );
            pair.same_keys(
                &mut shell,
                form,
                end..end,
                &[Keys("shift-right"), Keys("shift-right")],
            );
            pair.same_keys(
                &mut shell,
                form,
                start..start,
                &[Keys("ctrl-left"), Keys("ctrl-right")],
            );
            pair.same_keys(&mut shell, form, end..end, &[Keys("ctrl-right")]);
            pair.same_keys(&mut shell, form, start..start, &[Keys("ctrl-backspace")]);
            pair.same_keys(&mut shell, form, end..end, &[Keys("ctrl-delete")]);
            pair.same_keys(&mut shell, form, start..start, &[Keys("ctrl-shift-left")]);
            pair.same_keys(&mut shell, form, end..end, &[Keys("ctrl-shift-right")]);
        }
    }
    // A line ending is one unit: Delete before `\r\n` takes the pair (finding 5); a word delete
    // across trailing spaces.
    pair.same_keys(&mut shell, "Raven\r\n\r\nLark", 5..5, &[Keys("delete")]);
    pair.same_keys(&mut shell, "Raven  \n\nLark", 5..5, &[Keys("ctrl-delete")]);
    // R1: a letter typed right after Down at a block's last row lands in the block below, in the
    // same step (no frame between the key and the letter).
    let items = "- Raven\n- Larks";
    pair.reset(&mut shell, Which::Note, items, 3..3, false);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| {
        use gpui::EntityInputHandler as _;
        let input = note.input(cx);
        input.read(cx).focus_handle(cx).dispatch_action(
            &gpui_component::input::MoveDown,
            window,
            cx,
        );
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, "Q", window, cx)
        });
    });
    let typed = pair.state(&mut shell, Which::Note).0;
    assert!(
        typed.starts_with("- Raven\n") && typed.matches('Q').count() == 1,
        "the letter typed right after Down is in the next item: {typed:?}"
    );
    assert_eq!(*pair.note_words.borrow(), typed, "and on_change gave it");
    // R1: Up then Down across a block whose markup is hidden when drawn comes back to the same
    // byte: the run keeps its goal column.
    let marked = "The **strong** words of it\n\nplain words of the line here";
    let start = marked.find("words of the").unwrap() + 2;
    pair.reset(&mut shell, Which::Note, marked, start..start, false);
    shell.press("up up");
    let above = pair.state(&mut shell, Which::Note).1.start;
    assert!(
        above < marked.find('\n').unwrap(),
        "Up went into the first paragraph: {above}"
    );
    shell.press("down down");
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        start..start,
        "Down came back to the same byte"
    );
    // Typing, Enter, Enter twice; Home and End; the document's start and end.
    let at = NOTE.find("Pay the").unwrap() + 3;
    pair.same_keys(
        &mut shell,
        NOTE,
        at..at,
        &[
            Type("ab"),
            Keys("enter"),
            Type("c"),
            Keys("enter"),
            Keys("enter"),
            Type("d"),
        ],
    );
    pair.same_keys(
        &mut shell,
        NOTE,
        at..at,
        &[Keys("home"), Keys("end"), Keys("shift-home")],
    );
    pair.same_keys(
        &mut shell,
        NOTE,
        at..at,
        &[Keys("ctrl-home"), Keys("ctrl-end"), Keys("ctrl-shift-home")],
    );
    // Up and Down across blocks from a line start, and their Shift forms. (From a column
    // inside a line, the plain editor keeps its remembered column across both keys; the note
    // editor places it again from the caret at each crossing.)
    let item = NOTE.find("- [x] Feed").unwrap();
    pair.same_keys(
        &mut shell,
        NOTE,
        item..item,
        &[Keys("up"), Keys("down"), Keys("down")],
    );
    pair.same_keys(
        &mut shell,
        NOTE,
        item..item,
        &[Keys("shift-up"), Keys("shift-down"), Keys("shift-down")],
    );
    // Select all, then type; a paste of several blocks; a cut across blocks.
    pair.same_keys(&mut shell, NOTE, at..at, &[Keys("ctrl-a"), Type("z")]);
    pair.same_keys(
        &mut shell,
        NOTE,
        at..at,
        &[Insert("one\n\n- two\n\n> three")],
    );
    let (from, to) = (NOTE.find("Tonight").unwrap(), NOTE.find("Feed").unwrap());
    for which in [Which::Plain, Which::Note] {
        pair.reset(&mut shell, which, NOTE, from..to, false);
        shell.press("ctrl-x");
        let (words, selection, _) = pair.state(&mut shell, which);
        assert_eq!(
            words,
            format!("{}{}", &NOTE[..from], &NOTE[to..]),
            "{which:?}: the cut"
        );
        assert_eq!(selection, from..from);
    }
    // K5: a selection from block A into block C keeps A, B and C open; typing replaces it as
    // in the plain editor.
    let (a, c) = (
        NOTE.find("Tonight").unwrap() + 2,
        NOTE.find("Pay").unwrap() + 2,
    );
    pair.reset(&mut shell, Which::Note, NOTE, a..c, false);
    let open = pair.open_text(&mut shell);
    assert!(
        open.starts_with("## Tonight")
            && open.contains("The party left")
            && open.ends_with("- [ ] Pay the ferryman"),
        "A, B and C are open: {open:?}"
    );
    pair.same_keys(&mut shell, NOTE, a..c, &[Type("x")]);
    // Up from inside a line into a wrapped paragraph above lands on its last row at the
    // caret's x: the column is placed again from the wider seat's own layout.
    let words = "A paragraph long enough to wrap over several rows of the note editor, so that its last row starts well after its first word and ends short.\n- an item below it\n";
    let at = words.find("an item").unwrap() + 1;
    pair.reset(&mut shell, Which::Note, words, at..at, false);
    let caret = |shell: &mut Shell| {
        let note = pair.note.clone();
        shell
            .update(move |_, _, cx| note.caret_bounds(cx))
            .expect("the caret is drawn")
    };
    let before = caret(&mut shell);
    shell.press("up");
    let after = caret(&mut shell);
    assert!(
        pair.state(&mut shell, Which::Note).1.end <= words.find('\n').unwrap(),
        "Up went into the paragraph"
    );
    assert!(
        (f32::from(after.left()) - f32::from(before.left())).abs() < 12.0,
        "Up kept the caret's x: {before:?} then {after:?}"
    );
    // The same where the text area's last layout has a line at the caret's new row: a second
    // line of narrow letters under it must not give the column.
    let words = "- WWWWWWWWWWWWWWWWWWWWWWWW item\nLine one with some words\niiiiiiiiiiiiiiiiiiiiiiiiiiiiii\n";
    let at = words.find("with").unwrap() + 2;
    pair.reset(&mut shell, Which::Note, words, at..at, false);
    let before = caret(&mut shell);
    shell.press("up");
    let after = caret(&mut shell);
    assert!(pair.state(&mut shell, Which::Note).1.end < words.find('\n').unwrap());
    assert!(
        (f32::from(after.left()) - f32::from(before.left())).abs() < 20.0,
        "Up kept the caret's x over a stale line: {before:?} then {after:?}"
    );
}

/// K3: a walk from the note's start to its end and back, with Down and Up, then Right and
/// Left: the words stay byte for byte, `on_change` never fires, and each block opens as the
/// caret enters it and is drawn again as it leaves. On all three forms of the fixture.
#[test]
fn walking_the_note_changes_no_byte() {
    let mut shell = Shell::new("gpui-note-editor-walk", Seed::Campaign);
    for form in forms() {
        let pair = show(&mut shell, &form);
        pair.reset(&mut shell, Which::Note, &form, 0..0, false);
        let changes = pair.changes.get();
        let caret = |shell: &mut Shell| pair.state(shell, Which::Note).1.end;
        for (forward, backward, limit) in [("down", "up", 80), ("right", "left", form.len() + 4)] {
            let mut last = caret(&mut shell);
            let mut steps = 0;
            let segments = segments(&form);
            let mut visited = vec![0];
            while last < form.len() {
                shell.press(forward);
                let now = caret(&mut shell);
                // Down on the last line stays there, as in the plain editor.
                if forward == "down" && now == last && !form[last..].contains('\n') {
                    break;
                }
                if forward == "down" {
                    visited.push(segments.iter().rposition(|s| s.text.start <= now).unwrap());
                }
                assert!(now > last, "{forward} moved on from {last} in {form:?}");
                pair.consistent(&mut shell, forward);
                last = now;
                steps += 1;
                assert!(steps < limit, "{forward} reached the end");
            }
            while last > 0 {
                shell.press(backward);
                let now = caret(&mut shell);
                // Up on the first line keeps its column, as in the plain editor.
                if backward == "up" && now == last && !form[..last].contains('\n') {
                    break;
                }
                assert!(now < last, "{backward} moved back from {last}");
                pair.consistent(&mut shell, backward);
                last = now;
            }
            if forward == "down" {
                // R1: holding Down visits every segment once, in order.
                visited.dedup();
                assert_eq!(
                    visited,
                    (0..segments.len()).collect::<Vec<_>>(),
                    "Down visits each segment once in {form:?}"
                );
            }
            assert_eq!(
                pair.state(&mut shell, Which::Note).0,
                form,
                "no byte changed"
            );
        }
        assert_eq!(pair.changes.get(), changes, "on_change never fired");
    }
}

/// K4: Undo across blocks gives back each block's bytes and puts the caret back, opening its
/// block; Redo goes forward. A program's own write is one step; after words from elsewhere
/// Ctrl+Z does nothing.
#[test]
fn undo_goes_back_across_blocks() {
    let mut shell = Shell::new("gpui-note-editor-undo", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    let a = NOTE.find("Tonight").unwrap() + 7;
    pair.reset(&mut shell, Which::Note, NOTE, a..a, false);
    shell.type_text("!");
    let c = NOTE.find("Feed").unwrap() + 1;
    // The typed `!` moved C on by a byte.
    pair.note.set_caret_now(&mut shell, c + 1);
    shell.type_text("Q");
    let typed = pair.state(&mut shell, Which::Note).0;
    assert_eq!(
        typed,
        format!("{}!{}Q{}", &NOTE[..a], &NOTE[a..c], &NOTE[c..])
    );
    shell.press("ctrl-z");
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        format!("{}!{}", &NOTE[..a], &NOTE[a..])
    );
    shell.press("ctrl-z");
    let (words, selection, _) = pair.state(&mut shell, Which::Note);
    assert_eq!(words, NOTE, "both blocks are back");
    assert_eq!(selection, a..a, "the caret is back in A");
    let open = pair.open_text(&mut shell);
    assert_eq!(open, "## Tonight", "A is open");
    pair.consistent(&mut shell, "after Undo");
    assert_eq!(*pair.note_words.borrow(), NOTE, "Undo told the caller");
    shell.press("ctrl-y");
    shell.press("ctrl-y");
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        typed,
        "Redo went forward"
    );
    // The program's own write is one step that Ctrl+Z takes back.
    let written = format!("{typed}Ash.\n");
    let (note, model, words) = (pair.note.clone(), pair.note_words.clone(), written.clone());
    shell.update(move |_, window, cx| {
        *model.borrow_mut() = words.clone();
        let end = words.len();
        note.show_words(words, end..end, false, window, cx);
    });
    assert_eq!(pair.state(&mut shell, Which::Note).0, written);
    shell.press("ctrl-z");
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        typed,
        "Ctrl+Z took back the write"
    );
    // Words from elsewhere end the history.
    pair.other_words(&mut shell, "From disk.\n");
    shell.press("ctrl-z");
    assert_eq!(pair.state(&mut shell, Which::Note).0, "From disk.\n");
    // R8: an own write states its selection; Undo and Redo put the words and the caret back.
    pair.reset(&mut shell, Which::Note, "Raven.", 5..5, false);
    let (note, owner) = (pair.note.clone(), pair.note_words.clone());
    shell.update(move |_, window, cx| {
        let words = "Raven[[Lake]].";
        *owner.borrow_mut() = words.to_owned();
        note.show_words(words, 13..13, false, window, cx);
        note.focus(window, cx);
    });
    let written = pair.state(&mut shell, Which::Note);
    assert_eq!(written.1, 13..13, "the write left its caret");
    shell.press("ctrl-z ctrl-y");
    assert_eq!(
        pair.state(&mut shell, Which::Note),
        written,
        "Redo gave back the words and the caret"
    );
}

impl NoteHandle {
    /// Put the caret at `at` through the handle, as a page does, and let it draw.
    fn set_caret_now(&self, shell: &mut Shell, at: usize) {
        let note = self.clone();
        shell.update(move |_, window, cx| note.set_caret(at, window, cx));
    }
}

/// K6 and R6: while text is marked nothing re-seats; the DM's own move (an edge key, Up at the
/// first row, a press on another block, a task box) first ends the composition where it is, its
/// text plain at its place, and then acts.
#[test]
fn a_composition_ends_where_it_is_before_a_move() {
    let mut shell = Shell::new("gpui-note-editor-compose", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    let start = NOTE.find("Pay").unwrap() - 6;
    let end = NOTE.find("ferryman").unwrap() + "ferryman".len();
    let compose = |shell: &mut Shell, at: usize| {
        pair.reset(shell, Which::Note, NOTE, at..at, false);
        let note = pair.note.clone();
        shell.update(move |_, window, cx| note.compose("か", window, cx));
    };
    let marked = |shell: &mut Shell| {
        let note = pair.note.clone();
        shell.update(move |_, window, cx| {
            use gpui::EntityInputHandler as _;
            let input = note.input(cx);
            input.update(cx, |input, cx| {
                input.marked_text_range(window, cx).is_some()
            })
        })
    };
    let ended = |at: usize| format!("{}か{}", &NOTE[..at], &NOTE[at..]);
    // Nothing re-seats while text is marked.
    compose(&mut shell, start);
    let before = SET_VALUES.with(Cell::get);
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        SET_VALUES.with(Cell::get),
        before,
        "no re-seat while text is marked"
    );
    // An edge key, and Up on the first row: the composition ends first, then the key acts.
    for (at, key) in [(start, "left"), (end, "right"), (start, "up")] {
        compose(&mut shell, at);
        shell.press(key);
        let (words, selection, _) = pair.state(&mut shell, Which::Note);
        assert_eq!(
            words,
            ended(at),
            "{key}: the composition ended where it was"
        );
        assert!(!marked(&mut shell), "{key}: no text is marked after it");
        assert_ne!(selection, at + 3..at + 3, "{key} acted after it");
        pair.consistent(&mut shell, key);
    }
    // A press on another drawn block (the composed text stays where it was composed).
    compose(&mut shell, start);
    let quote = drawn(&mut shell, "The river is high");
    shell.click_at(gpui::point(quote.left() + px(30.0), quote.center().y));
    let (words, selection, _) = pair.state(&mut shell, Which::Note);
    assert_eq!(
        words,
        ended(start),
        "a press: the composition ended where it was"
    );
    let river = ended(start).find("> The river").unwrap();
    assert!(
        (river..river + 14).contains(&selection.start),
        "and the press placed the caret in the pressed block: {selection:?}"
    );
    // A task box press.
    compose(&mut shell, end);
    shell.click("Done");
    let words = pair.state(&mut shell, Which::Note).0;
    assert_eq!(
        words,
        ended(end).replacen("- [x] Feed", "- [ ] Feed", 1),
        "a task box: the composition ended, then the box changed"
    );
}

/// K7: `set_caret` far below opens that block and brings it into view; Down past the view's
/// bottom keeps the caret in view; a wheel scroll away stays until the selection changes.
#[test]
fn the_caret_comes_into_view() {
    let mut shell = Shell::new("gpui-note-editor-view", Seed::Campaign);
    let long: String = (0..60)
        .map(|n| format!("Line {n} of the long note.\n\n"))
        .collect();
    let pair = show(&mut shell, &long);
    let frame = shell.bounds("Note editor").expect("the note's frame");
    let in_view = |shell: &mut Shell| {
        let note = pair.note.clone();
        let caret = shell
            .update(move |_, _, cx| note.caret_bounds(cx))
            .expect("the caret is drawn");
        caret.top() >= frame.top() && caret.bottom() <= frame.bottom()
    };
    let far = long.find("Line 50").unwrap();
    pair.reset(&mut shell, Which::Note, &long, far..far, false);
    assert!(
        in_view(&mut shell),
        "set_caret far below brought the caret into view"
    );
    let open = pair.open_text(&mut shell);
    assert_eq!(open, "Line 50 of the long note.");
    for _ in 0..12 {
        shell.press("down");
        assert!(in_view(&mut shell), "Down kept the caret in view");
    }
    let middle = gpui::point(frame.left() + px(40.0), frame.center().y);
    shell.scroll(
        middle,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(600.0))),
        gpui::Modifiers::default(),
    );
    assert!(!in_view(&mut shell), "the wheel scrolled the caret away");
    shell.update(|_, _, cx| cx.notify());
    assert!(!in_view(&mut shell), "and it stays away on the next frame");
    shell.press("right");
    assert!(in_view(&mut shell), "a caret move brings it back");
    // PageUp and PageDown scroll the column by its height less a line; the caret stays.
    let caret = pair.state(&mut shell, Which::Note).1;
    let column = |shell: &mut Shell| {
        let note = pair.note.clone();
        shell.update(move |_, _, cx| {
            let scroll = &note.0.read(cx).scroll;
            (scroll.offset().y, scroll.bounds().size.height)
        })
    };
    let (before, height) = column(&mut shell);
    shell.press("pageup");
    let (up, _) = column(&mut shell);
    assert!(
        (f32::from(up - before) - f32::from(height - Type::Prose.line())).abs() <= 1.0,
        "PageUp scrolled a view less a line: {before:?} to {up:?}"
    );
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        caret,
        "PageUp moved no caret"
    );
    shell.press("pagedown");
    assert_eq!(column(&mut shell).0, before, "PageDown scrolled back");
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        caret,
        "PageDown moved no caret"
    );
}

/// K8: a quiet frame splits nothing, prepares nothing and sets no words.
#[test]
fn a_quiet_frame_does_nothing() {
    let mut shell = Shell::new("gpui-note-editor-quiet", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    let at = NOTE.find("Feed").unwrap();
    pair.reset(&mut shell, Which::Note, NOTE, at..at, false);
    let count = || {
        (
            splat_content_ui::note_editor::splits(),
            SET_VALUES.with(Cell::get),
            crate::gui::kit::markdown::PREPARES.with(Cell::get),
        )
    };
    let before = count();
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.notify());
    }
    assert_eq!(
        count(),
        before,
        "a quiet frame: no split, no set_value, no prepare"
    );
    // A seat change always writes the text area, even into equal words: two equal list items
    // share no text-area history.
    let twins = "- a\n- a\n";
    pair.reset(&mut shell, Which::Note, twins, 1..1, false);
    let before = SET_VALUES.with(Cell::get);
    shell.press("down");
    assert!(
        pair.state(&mut shell, Which::Note).1.start >= 4,
        "Down went to the second item"
    );
    assert!(
        SET_VALUES.with(Cell::get) > before,
        "the second item's equal words were written again"
    );
}

/// K9 and K10: the text area keeps the keyboard through a re-seat, and `bounds_at` gives the
/// caret's place after the crossing.
#[test]
fn the_keyboard_stays_through_a_crossing() {
    let mut shell = Shell::new("gpui-note-editor-focus", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    let at = NOTE.find("Pay the ferryman").unwrap() + "Pay the ferryman".len();
    pair.reset(&mut shell, Which::Note, NOTE, at..at, false);
    shell.press("right");
    let next = NOTE.find("Feed").unwrap() - 6;
    let note = pair.note.clone();
    let open =
        shell.update(move |_, _, cx| note.model(cx, |model| model.seat().unwrap().start().get()));
    assert_eq!(open, next, "Right crossed into the next item");
    shell.press("end");
    shell.type_text("Q");
    let end = NOTE.find("the horses").unwrap() + "the horses".len();
    assert_eq!(
        pair.state(&mut shell, Which::Note).0,
        format!("{}Q{}", &NOTE[..end], &NOTE[end..]),
        "the keys pressed after the crossing acted in the next block"
    );
    let note = pair.note.clone();
    let (focused, caret, open_start) = shell.update(move |_, window, cx| {
        (
            note.focused(window, cx),
            note.caret_bounds(cx),
            note.model(cx, |model| model.seat().unwrap().start().get()),
        )
    });
    assert!(focused, "the note kept the keyboard");
    assert_eq!(open_start, next, "the next block is open");
    let caret_at = pair.state(&mut shell, Which::Note).1.end;
    let caret = caret.expect("K10: bounds_at gives the caret's place");
    let frame = shell.bounds("Note editor").expect("the frame");
    assert!(
        frame.contains(&caret.origin),
        "the caret's place is in the note: {caret:?}"
    );
    let first = {
        let note = pair.note.clone();
        shell
            .update(move |_, _, cx| note.bounds_at(caret_at - 1, cx))
            .expect("the letter before")
    };
    assert_eq!(first.top(), caret.top(), "on the caret's line");
    // R1: the keyboard goes elsewhere right after Down at an edge, then back: what is typed is
    // the note's (no key waits on a frame).
    let items = "- Raven\n- Larks";
    pair.reset(&mut shell, Which::Note, items, 3..3, false);
    let (note, plain) = (pair.note.clone(), pair.plain.clone());
    shell.update(move |_, window, cx| {
        let input = note.input(cx);
        input.read(cx).focus_handle(cx).dispatch_action(
            &gpui_component::input::MoveDown,
            window,
            cx,
        );
        plain.focus(window, cx);
    });
    let note = pair.note.clone();
    shell.update(move |_, window, cx| note.focus(window, cx));
    shell.type_text("Q");
    assert!(
        pair.note_words.borrow().contains('Q'),
        "what is typed after coming back is saved: {:?}",
        pair.note_words.borrow()
    );
}

/// K11: the seat's type: a heading's own, `Mono` for a table, else `Prose`.
#[test]
fn a_heading_seat_takes_the_heading_type() {
    let mut shell = Shell::new("gpui-note-editor-type", Seed::Campaign);
    let pair = show(&mut shell, NOTE);
    for (words, ty) in [
        ("The Ashford", Type::Title),
        ("Tonight", Type::Section),
        ("| Wolf", Type::Mono),
        ("The party", Type::Prose),
    ] {
        let at = NOTE.find(words).unwrap() + 2;
        pair.reset(&mut shell, Which::Note, NOTE, at..at, false);
        let note = pair.note.clone();
        let height =
            shell.update(move |_, _, cx| note.caret_bounds(cx).map(|caret| caret.size.height));
        assert_eq!(
            height,
            Some(ty.line()),
            "{words}: the seat's type is {ty:?}"
        );
    }
    // R9: the styles follow the words the text area holds, whoever changed them: `## ` typed
    // before a paragraph's words gives it a section rule; `**x**` typed is styled at once.
    pair.reset(&mut shell, Which::Note, "Raven", 0..0, false);
    shell.type_text("## ");
    let note = pair.note.clone();
    let rules = shell.update(move |_, _, cx| note.0.read(cx).note.rules().as_ref().clone());
    assert_eq!(
        rules,
        vec!["## Raven".len()],
        "the typed heading has its rule"
    );
    shell.press("end");
    shell.type_text(" **x**");
    let note = pair.note.clone();
    let (styled, shown) = shell.update(move |_, _, cx| {
        let state = note.0.read(cx);
        (
            state.note.styled().to_string(),
            state.note.input().read(cx).value().to_string(),
        )
    });
    assert_eq!(styled, shown, "the styles are made from the words shown");
    let pair = show(&mut shell, NOTE);
    // F2: an open section heading keeps its rule on the row where the drawn heading has it.
    let heading = NOTE.find("## Tonight").unwrap();
    let below = NOTE.find("The party").unwrap();
    let note = pair.note.clone();
    shell.update(move |_, window, cx| note.set_caret(below, window, cx));
    // The heading's line, drawn (opening it moves no line: K12).
    let top = drawn(&mut shell, "Tonight").top();
    let rule_row = |shell: &mut Shell, at: usize| -> Option<u32> {
        let note = pair.note.clone();
        shell.update(move |_, window, cx| note.set_caret(at, window, cx));
        let frame = shell.bounds("Note editor").expect("the frame");
        let image = shell.screenshot();
        // Right of the heading's words: only the rule is drawn there.
        let x = f32::from(frame.left() + px(300.0)) as u32;
        let well = *image.get_pixel(x, f32::from(top + px(4.0)) as u32);
        let line = f32::from(Type::Section.line());
        (f32::from(top) as u32 + 4..(f32::from(top) + line) as u32 + 12)
            .find(|y| *image.get_pixel(x, *y) != well)
    };
    let closed = rule_row(&mut shell, below).expect("the drawn heading's rule");
    let open = rule_row(&mut shell, heading + 4);
    assert_eq!(
        open,
        Some(closed),
        "the open heading's rule is on the drawn rule's row"
    );
}

/// K12: opening a block moves nothing else. For every paragraph, heading, list item and blank
/// run, the window y of each later block's words is the same with that block open as at rest.
/// Exempt: a table, a code block, a figure, an embed, a comment, a rule (their source lines and
/// drawn height differ).
#[test]
fn opening_a_block_moves_nothing_else() {
    let mut shell = Shell::new("gpui-note-editor-parity", Seed::Campaign);
    let mut moved = Vec::new();
    // At the usual width and at a narrow one, where every wrap of the open block must agree.
    for width in [520.0, 300.0] {
        NOTE_WIDTH.with(|kept| kept.set(width));
        let pair = show(&mut shell, NOTE);
        let frame = shell.bounds("Note editor").expect("the frame");
        // Each block's words, found by their first words in what the Reader drew. Every tested block
        // has one after it.
        let marks = [
            "Tonight",
            "The party left",
            "Pay the ferryman",
            "Feed the horses",
            "Oats from",
            "Water them",
            "The river",
            "Later",
            "A long paragraph",
            "The end of the night",
        ];
        // Where each mark is in the document: its window y less the column's scroll, so a scroll
        // between two measures changes nothing.
        let place = |shell: &mut Shell| -> Vec<(usize, Option<f32>)> {
            let note = pair.note.clone();
            let scrolled =
                shell.update(move |_, _, cx| f32::from(note.0.read(cx).scroll.offset().y));
            let texts = shell.texts();
            marks
                .iter()
                .map(|mark| {
                    let at = NOTE.find(mark).unwrap();
                    let y = texts
                        .iter()
                        .find(|(words, bounds)| {
                            words.contains(mark)
                                && frame.contains(&bounds.origin)
                                && bounds.bottom() <= frame.bottom()
                        })
                        .map(|(_, bounds)| f32::from(bounds.top()) - scrolled);
                    (at, y)
                })
                .collect()
        };
        // At rest, the whole note is measured, the column scrolled through it.
        let mut rest: Vec<(usize, Option<f32>)> = marks
            .iter()
            .map(|mark| (NOTE.find(mark).unwrap(), None))
            .collect();
        for step in 0..12 {
            let note = pair.note.clone();
            shell.update(move |_, _, cx| {
                let scroll = note.0.read(cx).scroll.clone();
                scroll.set_offset(gpui::point(px(0.0), px(-200.0 * step as f32)));
                cx.refresh_windows();
            });
            for (kept, seen) in rest.iter_mut().zip(place(&mut shell)) {
                if kept.1.is_none() {
                    kept.1 = seen.1;
                }
            }
        }
        assert!(
            rest.iter().all(|(_, y)| y.is_some()),
            "every mark was measured at rest: {rest:?}"
        );
        for segment in segments(NOTE) {
            if !matches!(
                segment.kind,
                BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::Item | BlockKind::Blank
            ) || NOTE[segment.text.clone()].starts_with("![[")
                || segment.text.start >= NOTE.find("The end of the night").unwrap()
                // Exempt (ruled): a block whose shown inline markup can wrap a line differently.
                || (NOTE[segment.text.clone()].contains(['*', '`', '[', '_', '~'])
                    && !NOTE[segment.text.clone()].trim_start().starts_with("- ["))
            {
                continue;
            }
            let at = segment.text.start;
            pair.reset(&mut shell, Which::Note, NOTE, at..at, false);
            // The next block's mark in the middle of the frame (where it was at rest, if nothing
            // moved), so it can be measured.
            if let Some((_, Some(y))) = rest.iter().find(|(mark_at, _)| *mark_at > segment.text.end)
            {
                let (note, middle) = (pair.note.clone(), *y - f32::from(frame.size.height) / 2.0);
                shell.update(move |_, _, cx| {
                    let scroll = note.0.read(cx).scroll.clone();
                    scroll.set_offset(gpui::point(px(0.0), px(-middle.max(0.0))));
                    cx.refresh_windows();
                });
            }
            let open = place(&mut shell);
            // The next block's mark must be measured with this one open.
            let next = open
                .iter()
                .zip(&rest)
                .find(|((mark_at, _), _)| *mark_at > segment.text.end);
            match next {
                Some(((mark_at, Some(open)), (_, Some(drawn)))) => {
                    if (open - drawn).abs() > 1.0 {
                        moved.push(format!(
                        "at {width} px, with {:?} open, the block at {mark_at} moved from {drawn} to {open}",
                        &NOTE[segment.text.clone()]
                    ));
                    }
                }
                _ => moved.push(format!(
                    "at {width} px, with {:?} open, the next block was not measured",
                    &NOTE[segment.text.clone()]
                )),
            }
        }
    }
    NOTE_WIDTH.with(|kept| kept.set(520.0));
    assert!(
        moved.is_empty(),
        "opening a block moved others:\n{}",
        moved.join("\n")
    );
    // F1: the fixture's paragraph with no markup breaks at the same words open and drawn, at
    // every width of the sweep (a short note holds it, so it is in view at every width).
    let start = NOTE.find("A long paragraph").expect("the paragraph");
    let end = NOTE.find("Short line.").expect("its second line") + "Short line.".len();
    let words = format!("# Wrap\n\n{}\n\nAfter.\n", &NOTE[start..end]);
    let segment = "# Wrap\n\n".len()..words.find("\n\nAfter").expect("the end");
    let pair = show(&mut shell, &words);
    let mut differ = Vec::new();
    for width in sweep_widths() {
        NOTE_WIDTH.with(|kept| kept.set(width));
        shell.update(|_, _, cx| cx.notify());
        if let Err(error) = wrap_breaks(&mut shell, &pair.note, &words, segment.clone(), "A long") {
            differ.push(format!("at {width} px: {error}"));
        }
    }
    NOTE_WIDTH.with(|kept| kept.set(520.0));
    assert!(
        differ.is_empty(),
        "the open paragraph breaks where the drawn one does:\n{}",
        differ.join("\n")
    );
}

/// The model's segments and the Reader's written blocks are one truth: every segment starts a
/// drawn block, every drawn block starts a segment, and they agree on which are blank runs.
#[test]
fn segments_and_reader_blocks_start_on_the_same_lines() {
    let mut shell = Shell::new("gpui-note-editor-truth", Seed::Campaign);
    for form in forms() {
        let form2 = form.clone();
        let starts = shell.update(move |_, _, _| crate::gui::kit::markdown::written_starts(&form2));
        let segments = segments(&form);
        let segment_at = |at: usize| {
            segments
                .iter()
                .rposition(|segment| segment.text.start <= at)
                .unwrap()
        };
        for (n, segment) in segments.iter().enumerate() {
            assert!(
                starts.iter().any(|(at, _)| *at == segment.text.start),
                "segment {n} {:?} starts a drawn block: {starts:?}",
                &form[segment.text.clone()]
            );
        }
        for (at, blank) in &starts {
            let segment = &segments[segment_at(*at)];
            // The fixture's item that goes on after its nested item (`Water them at noon.`) is
            // a segment of its own and a drawn part of its own.
            assert_eq!(
                *at,
                segment.text.start,
                "the Reader's block at {at} starts a segment, not inside {:?}",
                &form[segment.text.clone()]
            );
            assert_eq!(
                *blank,
                segment.kind == BlockKind::Blank,
                "the block at {at} and its segment {:?} agree on a blank run",
                &form[segment.text.clone()]
            );
        }
    }
}

/// C: the cost of one typed key, from the key to the settled frame, for the fixture and an
/// invented note of about 100 KB, with its parts timed on their own: the segment split, the
/// Reader's prepare of the whole note, and the seat's source styles. Layout and drawing are the
/// rest. A report, not a check.
#[test]
#[ignore = "a timing report, not a check: run by hand"]
fn typing_cost_report() {
    use std::time::{Duration, Instant};
    let big: String = (0..1000)
        .map(|n| {
            format!(
                "## Scene {n}\n\nThe party met **Mara {n}** at the [[Old Mill]] and spoke of the *river*.\n- [ ] Ask about toll {n}\n"
            )
        })
        .collect();
    let mut shell = Shell::new("gpui-note-editor-cost", Seed::Campaign);
    for (name, note) in [("fixture", NOTE.to_owned()), ("100 KB", big)] {
        let pair = show(&mut shell, &note);
        let at = note.len() / 2;
        let at = (at..note.len())
            .find(|at| note.is_char_boundary(*at))
            .unwrap();
        pair.reset(&mut shell, Which::Note, &note, at..at, false);
        let mut keys = Vec::new();
        for _ in 0..10 {
            let start = Instant::now();
            shell.type_text("x");
            keys.push(start.elapsed());
        }
        keys.sort();
        let time = |work: &dyn Fn()| {
            let start = Instant::now();
            for _ in 0..10 {
                work();
            }
            start.elapsed() / 10
        };
        let split = time(&|| {
            let _ = segments(&note);
        });
        let prepare = {
            let note = note.clone();
            let mut best = Duration::MAX;
            for _ in 0..5 {
                let note = note.clone();
                let took = shell.update(move |_, _, _| {
                    let start = Instant::now();
                    let _ = crate::gui::kit::markdown::written_starts(&note);
                    start.elapsed()
                });
                best = best.min(took);
            }
            best
        };
        let seat = {
            let note = pair.note.clone();
            shell.update(move |_, _, cx| {
                note.model(cx, |model| model.view().unwrap().text.to_owned())
            })
        };
        let styles = time(&|| {
            let _ = crate::gui::kit::markdown_source::style(&seat);
        });
        let quiet = shell.frame_cost(10);
        println!(
            "typing cost, {name} ({} bytes): key to settled frame median {:?} (min {:?}, max {:?}); segments {split:?}; Reader prepare {prepare:?}; seat styles {styles:?}; one quiet frame {quiet:?}",
            note.len(),
            keys[keys.len() / 2],
            keys[0],
            keys[keys.len() - 1]
        );
    }
}

#[test]
fn recheck_vertical_goal_after_short_line_in_open_block() {
    let mut shell = Shell::new("recheck-short-goal", Seed::Campaign);
    let words = "Maplewood paths\nx\n## Maplewood paths";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 9..9, false);
    shell.press("down");
    assert_eq!(
        pair.state(&mut shell, Which::Note).1.end,
        words.find("\n##").unwrap()
    );
    shell.press("down");
    let at = pair.state(&mut shell, Which::Note).1.end;
    let heading = words.find("##").unwrap();
    assert!(
        at >= heading + 6,
        "the goal from 'Maplewood' survives the one-letter row: byte {at} in heading starting at {heading}"
    );
}

#[test]
fn recheck_compose_then_click_below() {
    let mut shell = Shell::new("recheck-end-after-mark", Seed::Campaign);
    let words = "Birch\n\nAlder";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 2..2, false);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    let last = drawn(&mut shell, "Alder");
    shell.click_at(gpui::point(last.left() + px(8.0), last.bottom() + px(36.0)));
    shell.type_text("X");
    assert_eq!(*pair.note_words.borrow(), "Biかrch\n\nAlderX");
}

#[test]
fn recheck_composition_then_home() {
    let mut shell = Shell::new("recheck-home-mark", Seed::Campaign);
    let words = "Birch\n\nAlder";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 2..2, false);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    shell.press("home");
    assert_eq!(
        *pair.note_words.borrow(),
        "Biかrch\n\nAlder",
        "the marked letters were delivered before Home moved away"
    );
    assert_eq!(pair.state(&mut shell, Which::Note).1, 0..0);
}

#[test]
fn recheck_task_press_then_undo() {
    let mut shell = Shell::new("recheck-task-undo", Seed::Campaign);
    let words = "Birch\n\n- [ ] Count leaves";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 2..2, false);
    shell.click("Open");
    assert!(pair.note_words.borrow().contains("[x]"));
    shell.press("ctrl-z");
    assert_eq!(
        *pair.note_words.borrow(),
        words,
        "Undo after ticking the task"
    );
}

#[test]
fn recheck_shift_vertical_across_plain_blocks_and_back() {
    let mut shell = Shell::new("recheck-shift-goal", Seed::Campaign);
    let words = "Birch grove\n\nBirch grove\n\nBirch grove";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 7..7, false);
    let mut stops = Vec::new();
    for _ in 0..4 {
        shell.press("shift-down");
        stops.push(pair.state(&mut shell, Which::Note).1.end);
    }
    eprintln!("Shift+Down selection ends: {stops:?}");
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        7..words.rfind("Birch").unwrap() + 7
    );
    shell.press("shift-up shift-up shift-up shift-up");
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        7..7,
        "return to the anchor at its original column"
    );
}

#[test]
fn recheck_equal_styled_seats() {
    let mut shell = Shell::new("recheck-equal-styles", Seed::Campaign);
    let words = "- **Moss**\n- **Moss**";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Note, words, 3..3, false);
    let styles = |shell: &mut Shell| {
        let note = pair.note.clone();
        shell.update(move |_, _, cx| note.input(cx).read(cx).decorations().to_vec())
    };
    let first = styles(&mut shell);
    assert!(!first.is_empty(), "first item's markup has decorations");
    shell.press("down");
    assert!(pair.state(&mut shell, Which::Note).1.end > words.find('\n').unwrap());
    assert_eq!(
        styles(&mut shell),
        first,
        "second item has the same visible markup"
    );
}
