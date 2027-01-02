//! The note editor through the window, with the links of a real campaign. In a case, `‸` is the
//! caret and `«…»` the selected words.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::{EditAnswer, NoteEditor, NoteHandle};
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell, pointer};
use crate::gui::kit::{self, ProseSize, markdown::FOCUSED};
use crate::gui::links::Host;
use crate::gui::theme::{Type, TypeFace as _};
use gpui::{
    App, Bounds, ClipboardItem, Modifiers, MouseButton, Pixels, Point, Window, point, prelude::*,
    px,
};
use splat_content_ui::note_draft::NoteBody;
use splat_note_editor::{HIDDEN_WORDS, KEEPS_WORDS, NO_STYLE, UNDER_TABLE};
use std::cell::{Cell, RefCell};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::time::Duration;

const NOTE: &str = "# The Ashford Road

## Tonight

The party left **Brindle Hollow** at dawn and took the *old* road east, toward [the ford](https://example.com/ford) and [[Verori]].

- [ ] Pay the ferryman
- [x] Feed the horses
  - Oats from the mill

> The river is high this week.

| Name | HP |
| --- | --- |
| Wolf | 11 |

```
let toll = 3;
```

> [!note] Tolls
> Two silver a head.

## Later

A long paragraph that keeps going so that it wraps over several rows in the editor: the road bends past the mill, the old watchtower, the three standing stones and the inn where the cook keeps a ledger.

The end of the night.
";

thread_local! {
    static READS: Cell<usize> = const { Cell::new(0) };
}

/// Counts work over the whole note. A frame with no change does none.
pub(super) fn count_read() {
    READS.set(READS.get() + 1);
}

/// A note editor in place of the page, with one more control after it.
struct Bench {
    shell: Shell,
    note: NoteHandle,
    draft: Rc<RefCell<NoteBody>>,
    size: Rc<Cell<(f32, f32)>>,
    tile: Rc<Cell<Option<ProseSize>>>,
    /// The note is a field with these rows, on a page that scrolls.
    rows: Rc<Cell<Option<usize>>>,
}

impl Deref for Bench {
    type Target = Shell;
    fn deref(&self) -> &Shell {
        &self.shell
    }
}

impl DerefMut for Bench {
    fn deref_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }
}

/// The words of a case, and what its marks select.
fn unmark(marked: &str) -> (String, Range<usize>) {
    let words = marked.replace(['‸', '«', '»'], "");
    let start = marked.find(['‸', '«']).expect("a caret in the case");
    let len = marked
        .find('»')
        .map_or(0, |end| end - start - '«'.len_utf8());
    (words, start..start + len)
}

fn mark(words: &str, range: Range<usize>) -> String {
    let (before, rest) = words.split_at(range.start);
    let (within, after) = rest.split_at(range.len());
    match within {
        "" => format!("{before}‸{after}"),
        _ => format!("{before}«{within}»{after}"),
    }
}

impl Bench {
    fn new(name: &str) -> Self {
        Self::over(Shell::new(name, Seed::Empty))
    }

    fn over(shell: Shell) -> Self {
        Self::with(shell, |window, cx| NoteHandle::new("", window, cx))
    }

    fn with(mut shell: Shell, note: impl FnOnce(&mut Window, &mut App) -> NoteHandle) -> Self {
        let draft: Rc<RefCell<NoteBody>> = Rc::default();
        let size = Rc::new(Cell::new((520., 560.)));
        let tile: Rc<Cell<Option<ProseSize>>> = Rc::default();
        let note = shell.update(|_, window, cx| note(window, cx));
        let (shown, edits, sized) = (note.clone(), draft.clone(), size.clone());
        let words = tile.clone();
        let rows: Rc<Cell<Option<usize>>> = Rc::default();
        let field = rows.clone();
        shell.show_preview(Rc::new(move |root, window, cx| {
            let links = crate::gui::links::note_links(root, cx, Host::Session(None));
            let (snapshot, steps, edits) =
                (edits.borrow().snapshot(), edits.clone(), edits.clone());
            let editor = NoteEditor::new("note-editor", snapshot, links)
                .handle(&shown)
                .name("Note editor")
                .file(std::path::Path::new("Notes/Note.md"))
                .managed(crate::world::texts::managed_block)
                .fill()
                .on_edit(move |edit, base, _, _| {
                    let mut draft = edits.borrow_mut();
                    let applied = Some(draft.edit(base, edit));
                    let now = draft.snapshot();
                    Some(EditAnswer { applied, now })
                })
                .on_step(move |back, _, _| {
                    let mut draft = steps.borrow_mut();
                    draft.step(back).then(|| draft.snapshot())
                });
            let editor = match words.get() {
                Some(size) => editor.in_tile(size),
                None => editor,
            };
            let (width, height) = sized.get();
            if let Some(rows) = field.get() {
                let space = || gpui::div().h(px(600.));
                let page = kit::v_flex().child(space()).child(editor.rows(rows));
                let page = kit::scroll_column("note-page", page.child(space()));
                // The page has a margin of 8 px above and below.
                let view = window.viewport_size().height - px(16.);
                return gpui::div()
                    .w(px(width))
                    .h(view)
                    .child(page)
                    .into_any_element();
            }
            let editor = gpui::div().w(px(width)).h(px(height)).child(editor);
            let next = kit::Button::quiet("next-control", "Next control");
            let page = kit::v_flex().gap(px(16.)).child(editor);
            page.child(next.on_click(|_, _, _| {})).into_any_element()
        }));
        Self {
            shell,
            note,
            draft,
            size,
            tile,
            rows,
        }
    }

    /// Words from the file: no history.
    fn load(&mut self, words: &str) {
        let now = {
            let mut draft = self.draft.borrow_mut();
            draft.act(words);
            draft.snapshot()
        };
        let note = self.note.clone();
        self.update(move |_, window, cx| note.follow(&now, window, cx));
    }

    /// The page's own write: one step of the history.
    fn write(&mut self, marked: &str) {
        let (words, range) = unmark(marked);
        let now = {
            let mut draft = self.draft.borrow_mut();
            draft.own_words(words, Some((range, false)));
            draft.snapshot()
        };
        let note = self.note.clone();
        self.update(move |_, window, cx| note.follow(&now, window, cx));
    }

    fn select(&mut self, range: Range<usize>, reversed: bool) {
        let note = self.note.clone();
        self.update(move |_, window, cx| {
            note.select_with_direction(range, reversed, window, cx);
            note.focus(window, cx);
        });
    }

    fn set(&mut self, marked: &str) {
        let (words, range) = unmark(marked);
        self.load(&words);
        self.select(range, false);
    }

    /// The words, the same in the editor and in the draft.
    fn words(&mut self) -> String {
        let words = self.inspect(|cx| self.note.read(cx).words.to_string());
        assert_eq!(
            words,
            self.draft.borrow().as_str(),
            "the draft has every word"
        );
        words
    }

    /// The number of the current match of Find, from 0.
    fn current(&mut self) -> Option<usize> {
        self.inspect(|cx| self.note.search(cx).current())
    }

    fn selection(&mut self) -> Range<usize> {
        self.inspect(|cx| self.note.read(cx).selection)
    }

    fn marked(&mut self) -> String {
        mark(&self.words(), self.selection())
    }

    #[track_caller]
    fn expect(&mut self, marked: &str) {
        assert_eq!(self.marked(), marked);
    }

    #[track_caller]
    fn expect_words(&mut self, words: &str) {
        assert_eq!(self.words(), words);
    }

    /// Each case: the note, the keys, the note after them. An edit by one key is one step back.
    #[track_caller]
    fn keys(&mut self, cases: &[(&str, &str, &str)]) {
        for (before, keys, after) in cases {
            self.set(before);
            // A caret in a table is in a cell, not in the table's source.
            self.press("ctrl-end up");
            self.select(unmark(before).1, false);
            self.press(keys);
            assert_eq!(self.marked(), *after, "{keys} on {before:?}");
            if !keys.contains(' ') && unmark(before).0 != unmark(after).0 {
                self.press("ctrl-z");
                assert_eq!(self.marked(), *before, "Undo of {keys}");
            }
        }
    }

    fn compose(&mut self, letters: &str) {
        let (note, letters) = (self.note.clone(), letters.to_owned());
        self.update(move |_, window, cx| note.compose(&letters, window, cx));
    }

    fn commit(&mut self, letters: &str) {
        let (note, letters) = (self.note.clone(), letters.to_owned());
        self.update(move |_, window, cx| note.commit(&letters, window, cx));
    }

    fn dragged(&mut self) -> bool {
        self.inspect(|cx| self.note.model(cx, super::NoteModel::holding))
    }

    /// A little right of the byte's left edge, in the middle of its row.
    fn at(&mut self, byte: usize) -> Point<Pixels> {
        let note = self.note.clone();
        place(self, &note, byte).unwrap_or_else(|| panic!("byte {byte} is drawn"))
            + point(px(1.), px(0.))
    }

    fn of(&mut self, words: &str) -> usize {
        self.words()
            .find(words)
            .unwrap_or_else(|| panic!("{words:?} is in the note"))
    }

    /// Whether the dots of a link to no note are under `words`.
    fn dotted(&mut self, words: &str) -> bool {
        let at = self.of(words);
        let [from, to] = [at, at + words.len() - 1].map(|at| self.at(at));
        self.has_missing_mark(Bounds::from_corners(from, to + point(px(0.), px(12.))))
    }

    fn click_word(&mut self, words: &str) {
        let at = self.of(words);
        let at = self.at(at);
        self.click_at(at);
    }

    fn right(&mut self, words: &str) {
        let at = self.of(words) + 1;
        let at = self.at(at);
        self.right_at(at);
    }

    fn right_at(&mut self, at: Point<Pixels>) {
        self.pointer_batch(pointer::click(at, MouseButton::Right, Modifiers::default(), 1).into());
    }

    fn cell(&mut self) -> Option<(usize, usize)> {
        self.inspect(|cx| {
            let cell = |model: &super::NoteModel| model.active_cell().map(|c| (c.row, c.column));
            self.note.model(cx, cell)
        })
    }

    /// On the last letters of the word in a table's cell.
    fn cell_at(&mut self, word: &str) -> Point<Pixels> {
        let drawn = self.text_bounds(|drawn| drawn == word);
        let drawn = drawn.unwrap_or_else(|| panic!("{word} is drawn"));
        point(drawn.right() - px(14.), drawn.center().y)
    }

    fn focused(&mut self) -> bool {
        let note = self.note.clone();
        self.read_window(move |window, cx| note.focused(window, cx))
    }

    fn rows(&mut self) -> Option<usize> {
        let note = self.note.clone();
        self.update(move |_, _, cx| note.link_rows(cx))
    }

    fn painted(&mut self, words: &str) -> bool {
        self.has_text(|drawn| drawn.contains(words))
    }

    /// The editor keeps a fixed measure. At every window size the full hint
    /// must fit outside the frame, even if a short window needs a different side.
    fn check_and_pick_by_mouse(&mut self, capture: &str, words: &str) {
        for (width, height) in [
            (1200., 800.),
            (960., 640.),
            (960., 1080.),
            (1920., 1080.),
            (1920., 2160.),
            (3840., 2160.),
        ] {
            self.resize(width, height);
            self.capture_layout(capture);
            let row = self.expect_unclipped(words);
            assert!(self.drawn_in(row).contains('…'));
            self.expect_picker_hint(words);
        }
        self.resize(1200., 800.);

        // Move the keyboard off the choice so only a hover can show its hint.
        self.press("up");
        assert!(!self.shows_text(words));
        let row = self.expect_unclipped(words);
        let (_, cut) = self
            .drawn_words()
            .into_iter()
            .find(|(text, at)| row.contains(&at.center()) && text.ends_with('…'))
            .expect("a shortened label in the choice");
        self.hint_at(cut.center(), words);
        self.expect_picker_hint(words);
        self.capture_step(&format!("{capture}-hover"));
        self.click_at(cut.center());
    }

    fn expect_picker_hint(&mut self, words: &str) {
        let picker = self.expect_unclipped("Link picker");
        let hint = self.expect_text(words.into());
        assert!(!picker.intersects(&hint), "{hint:?} covers {picker:?}");
        let view = Bounds::new(Default::default(), self.shell.size());
        assert_eq!(hint.intersect(&view), hint);
        let (_, painted) = self
            .drawn_words()
            .into_iter()
            .find(|(text, at)| text == words && at.intersects(&hint))
            .expect("the complete hint over the cut choice");
        assert_eq!(painted.intersect(&view), painted);
    }
}

fn wavy(shell: &mut Shell) -> usize {
    shell.read_window(|window, _| {
        let lines = window.painted_underlines();
        lines.iter().filter(|line| line.wavy.as_bool()).count()
    })
}

/// Where `byte` is on the frame: its left edge, in the middle of its row.
fn place(shell: &Shell, note: &NoteHandle, byte: usize) -> Option<Point<Pixels>> {
    shell.inspect(|cx| place_in(note, byte, cx))
}

fn place_in(note: &NoteHandle, byte: usize, cx: &App) -> Option<Point<Pixels>> {
    match note.bounds_at(byte, cx) {
        Some(open) => Some(point(open.left(), open.center().y)),
        None => {
            let drawn = note.drawn_point(byte, cx)?;
            let line = note.0.read(cx).size.line(Type::Prose);
            Some(point(drawn.x, drawn.y + line / 2.))
        }
    }
}

impl Shell {
    /// Drop at “ford”. Change pages and optionally drop again before the first copy finishes.
    pub(crate) fn change_page_during_drop(
        &mut self,
        note: &NoteHandle,
        file: &std::path::Path,
        key: &str,
        retry: Option<&std::path::Path>,
    ) -> std::path::PathBuf {
        use gpui::FileDropEvent::{Entered, Pending, Submit};
        let root = self.campaign().path;
        let source = root.parent().unwrap().join("Ford.png");
        let copy = file.with_file_name("Ford.png");
        image::RgbImage::from_pixel(24, 24, image::Rgb([40, 160, 80]))
            .save(&source)
            .unwrap();
        let before = self.inspect(|cx| note.read(cx));
        let at = before.words.find("ford").unwrap();
        let over = |cx: &App| place_in(note, at, cx).unwrap() + point(px(1.), px(0.));
        let position = self.inspect(over);
        self.hold_files(position, &[source.to_str().unwrap()]);
        assert!(self.inspect(|cx| note.holds_drop(cx)));
        assert!(!self.read_window(|window, cx| note.focused(window, cx)));
        self.in_window(|window, cx| {
            let drop = Submit { position };
            window.dispatch_event(gpui::PlatformInput::FileDrop(drop), cx);
            assert!(!copy.exists(), "page switch before the image is saved");
            let key = gpui::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
            window.dispatch_keystroke(key, cx);
            window.refresh();
            window.draw(cx).clear(cx);
            if let Some(other) = retry {
                let position = over(cx);
                let paths = gpui::ExternalPaths(vec![other.to_owned()].into());
                for event in [Entered { position, paths }, Pending { position }] {
                    window.dispatch_event(gpui::PlatformInput::FileDrop(event), cx);
                }
                window.refresh();
                window.draw(cx).clear(cx);
                assert!(note.holds_drop(cx), "the editor received the second drag");
                assert_eq!(note.read(cx), before, "same words, revision and selection");
                window.dispatch_event(gpui::PlatformInput::FileDrop(Submit { position }), cx);
                assert!(!copy.exists(), "both drops precede publication");
            }
        });
        source
    }

    pub(crate) fn drop_in_panel_before_world(&mut self, note: &NoteHandle, file: &std::path::Path) {
        let root = self.campaign().path;
        let before = self.inspect(|cx| note.read(cx).words.to_string());
        let at = before.find("ford").unwrap();
        let source = self.change_page_during_drop(note, file, "ctrl-alt-5", None);
        let copy = file.with_file_name("Ford.png");
        assert_eq!(self.page(), crate::Page::World);
        let inside = copy.strip_prefix(&root).unwrap().display();
        let mut expected = before;
        expected.insert_str(at, &format!("![[{inside}]]"));
        let words = self.inspect(|cx| note.read(cx).words.to_string());
        assert_eq!(words, expected, "the same panel still owns the drop");
        assert_eq!(
            std::fs::read(&copy).unwrap(),
            std::fs::read(source).unwrap()
        );
        assert!(!self.read_window(|window, cx| note.focused(window, cx)));
        self.expect_unclipped("Undo add “Ford.png”");
    }
}

fn sheet() -> gpui::Image {
    gpui::Image::from_bytes(gpui::ImageFormat::Png, b"\x89PNG\r\n\x1a\n image".to_vec())
}

/// `html` as another program copies it, with `text` for a plain paste.
fn rich(text: &str, html: &str) -> ClipboardItem {
    ClipboardItem::new_string_with_metadata(text.to_owned(), html.to_owned())
}

#[test]
fn keys_edit_the_markdown_and_undo_in_one_step() {
    let mut bench = Bench::new("note-keys");
    bench.keys(&[
        // Enter continues what the caret is in; on an empty line it ends the list or the quote, and
        // a blank line parts the words typed next from it.
        ("- [x] Count oaks‸", "enter", "- [x] Count oaks\n- [ ] ‸"),
        ("- [x] Count\n- [ ] ‸", "enter", "- [x] Count\n\n‸"),
        ("- go **far‸**", "enter", "- go **far**\n- ‸"),
        ("- [x] Count‸", "shift-enter", "- [x] Count\n‸"),
        // The indent of an item's line is no words: it goes with its line break.
        ("- First\n\n  ‸second", "backspace", "- First\n‸  second"),
        ("- First\n  ‸second", "backspace", "- First‸second"),
        // A `>` that is text is a word, and it stays.
        (
            "> Hit if `1d20 + 5\n> ‸    >= 15` to hit.",
            "backspace",
            "> Hit if `1d20 + 5‸    >= 15` to hit.",
        ),
        ("> > ash\n> ‸oak", "backspace", "> > ash‸oak"),
        ("- > ash\n  > ‸oak", "backspace", "- > ash‸oak"),
        ("- > ash‸\n  > oak", "enter", "- > ash\n  > ‸\n  > oak"),
        ("- > ‸", "enter", "- ‸"),
        ("> a‸\n> b", "enter", "> a\n> ‸\n> b"),
        ("- ```‸", "enter", "- ```\n‸"),
        // Tab nests an item under the one above it; outside a list it leaves the note.
        ("- ash\n  - b‸irch", "tab", "- ash\n  - b‸irch"),
        // Going out, it takes the next items of its list as its own.
        (
            "- ash\n  - b‸irch\n  - elm\n  - fir",
            "shift-tab",
            "- ash\n- b‸irch\n  - elm\n  - fir",
        ),
        (
            "1. ash\n   1. b‸irch\n   2. elm",
            "ctrl-[",
            "1. ash\n2. b‸irch\n   1. elm",
        ),
        // In a quote too.
        (
            "> - ash\n>   - b‸irch\n>   - elm",
            "shift-tab tab",
            "> - ash\n>   - b‸irch\n>     - elm",
        ),
        ("- ash\n- b‸irch", "ctrl-]", "- ash\n  - b‸irch"),
        ("- ash\n  - b‸irch", "ctrl-[", "- ash\n- b‸irch"),
        ("- ash‸", "ctrl-]", "- ash‸"),
        // Ctrl with a digit makes the line a heading or plain words. The caret stays at its letter.
        ("Ash\ne‸lm", "ctrl-2", "Ash\n## e‸lm"),
        ("## e‸lm ##", "ctrl-4", "#### e‸lm"),
        ("- e«l»m", "ctrl-1", "- # e«l»m"),
        ("## e«l»m", "ctrl-0", "e«l»m"),
        ("## e‸lm", "ctrl-2", "## e‸lm"),
        ("> ash\n> e‸lm", "ctrl-0", "ash\ne‸lm"),
        (
            "1. ash\n2. e‸lm\n3. fir",
            "ctrl-0",
            "1. ash\n\ne‸lm\n\n3. fir",
        ),
        // Each selected line, in one step.
        (
            "a«sh\n\n- elm\n\n## fi»r\noak",
            "ctrl-2",
            "## a«sh\n\n- ## elm\n\n## fi»r\noak",
        ),
        ("«## ash\n\nelm\n\n# fir»", "ctrl-0", "«ash\n\nelm\n\nfir»"),
        ("«ash\n\n## elm»", "ctrl-0", "«ash\n\nelm»"),
        ("«Road\n===»\n\nelm", "ctrl-2", "## «Road»\n\nelm"),
        // A blank line parts a heading that goes from the words above and below.
        (
            "ash\n«## Road\nIt is wet.\n\n## Gate»",
            "ctrl-0",
            "ash\n\n«Road\n\nIt is wet.\n\nGate»",
        ),
        ("«ash\nelm»", "ctrl-2 ctrl-0", "«ash\n\nelm»"),
        ("- «## ash\n- ## elm»", "ctrl-0", "- «ash\n- elm»"),
        ("«## Oak\n2. ## Asp»", "ctrl-0", "«Oak\n\n2. Asp»"),
        ("«ash\n\n- [ ] elm»", "ctrl-1", "«ash\n\n- [ ] elm»"),
        // Backspace takes the mark of an item: the task box, then a level, then the bullet.
        (
            "- ash\n  - [ ] ‸elm\n- fir",
            "backspace ctrl-backspace backspace",
            "- ash\n\n‸elm\n\n- fir",
        ),
        ("1. ash\n2. ‸", "backspace", "1. ash\n‸"),
        // It takes the mark of a heading, a quote and a box too, and the words stay in place.
        (
            "Ash\n\n> ## ‸Oak\n> Elm",
            "backspace ctrl-backspace",
            "Ash\n\n‸Oak\n\nElm",
        ),
        ("Ash\n\n## ‸Oak", "backspace backspace", "Ash\n‸Oak"),
        ("- ## **‸Oak** elm", "backspace", "- ‸**Oak** elm"),
        ("Ash\n\n- **‸Oak**", "backspace", "Ash\n\n‸**Oak**"),
        ("Ash\n\n- ‸**Oak**", "backspace", "Ash\n\n‸**Oak**"),
        // A link in a heading stays as it is.
        (
            "## ‸See [Gate](gate.md)",
            "backspace",
            "‸See [Gate](gate.md)",
        ),
        ("## ‸Meet [[Oak]]", "backspace", "‸Meet [[Oak]]"),
        ("> [!warning] ‸Ice\n> Thin.", "backspace", "‸Ice\nThin."),
        ("> Ash\n> ‸Elm", "backspace", "> Ash‸Elm"),
        // An item that cannot go one level out loses its bullet where it is.
        (
            "1. Market\n   1. ‸Buy\n   2. Sell",
            "backspace",
            "1. Market\n\n   ‸Buy\n\n   2. Sell",
        ),
        (
            "- ash\n  - ‸elm\n\n  tail",
            "backspace",
            "- ash\n\n  ‸elm\n\n  tail",
        ),
        (
            "> - ash\n>   - ‸elm\n>   - fir",
            "ctrl-backspace",
            "> - ash\n>\n>   ‸elm\n>\n>   - fir",
        ),
        (
            "> - ash\n>   - ‸elm",
            "backspace backspace",
            "> - ash\n>\n> ‸elm",
        ),
        // Tab on a new item waits for words, until the caret moves.
        ("- ash\n- ‸", "tab left right backspace", "- ash\n‸"),
        // Bold and italic go around words, and off again.
        ("Birch «Count» oaks", "ctrl-b", "Birch **«Count»** oaks"),
        ("Birch **«Count»** oaks", "ctrl-b", "Birch «Count» oaks"),
        ("[[«Verori»]]", "ctrl-b", "[[«Verori»]]"),
        // Backspace and Delete at an edge join two blocks.
        ("Ash\n\n‸Elm", "backspace", "Ash\n‸Elm"),
        ("Ash‸\n\nElm", "delete", "Ash‸\nElm"),
        ("Raven‸  \n\nLark", "ctrl-delete", "Raven‸\n\nLark"),
        ("Old «words»", "delete", "Old ‸"),
    ]);
    // A press before the first letter of a closed item is at its mark too.
    bench.set("Ash‸\n\n- **Oak**");
    let oak = bench.of("Oak");
    let oak = bench.at(oak);
    bench.click_at(oak);
    bench.press("backspace");
    bench.expect_words("Ash\n\n**Oak**");
    bench.press("ctrl-z");
    bench.expect_words("Ash\n\n- **Oak**");
    // Letters typed before a key are a step of their own, and Redo goes forward again.
    bench.set("- Count‸");
    bench.type_text(" oaks");
    bench.press("enter");
    bench.type_text("Sit");
    for back in ["- Count oaks\n- ‸", "- Count oaks‸", "- Count‸"] {
        bench.press("ctrl-z");
        bench.expect(back);
    }
    bench.press("ctrl-shift-z ctrl-y ctrl-y");
    bench.expect("- Count oaks\n- Sit‸");
    // The DM's numbers are rounds. They stay, also when a new item makes one of them its place.
    let rounds = "3. Guards arrive\n5. Dragon lands";
    bench.set(&format!("1. Alarm‸\n{rounds}"));
    bench.press("enter");
    bench.type_text("Smoke");
    bench.press("enter");
    bench.expect(&format!("1. Alarm\n2. Smoke\n3. ‸\n{rounds}"));
    for back in ["1. Alarm\n2. Smoke‸", "1. Alarm\n2. ‸", "1. Alarm‸"] {
        bench.press("ctrl-z");
        bench.expect(&format!("{back}\n{rounds}"));
    }
    // A style with no words selected takes the words typed until the same key, and says so at the
    // caret.
    for (before, typed, after) in [
        ("At ‸", "^bthe old mill^b, ash", "At **the old mill**, ash‸"),
        ("At ‸", "^ithe ^bold^b mill", "At *the **old** mill‸*"),
        (
            "| A |\n| --- |\n| ‸ |",
            "^bold^b mill",
            "| A |\n| --- |\n| **old** mill‸ |",
        ),
    ] {
        bench.set(before);
        let mut parts = typed.split('^');
        bench.type_text(parts.next().unwrap());
        for part in parts {
            bench.press(&format!("ctrl-{}", &part[..1]));
            let refused = bench.shows_text(NO_STYLE);
            assert!(!refused, "{typed} is refused");
            for letter in part[1..].chars() {
                bench.type_text(letter.encode_utf8(&mut [0; 4]));
            }
        }
        assert_eq!(bench.marked(), after, "{typed} on {before:?}");
    }
    bench.set("At ‸");
    bench.press("ctrl-b ctrl-i");
    assert!(bench.shows_text("Bold and italic"));
    bench.type_text("dusk");
    bench.expect_words("At ***dusk***");
    // Backspace never takes a letter of a hidden mark. It says why the mark stays.
    let rows = "- ‸ash\n| A |\n| --- |\n| a | b |";
    bench.set(rows);
    bench.press("backspace");
    bench.expect(rows);
    assert!(bench.shows_text(super::keys::KEEPS_MARK));
    // The empty line under a table stays: without it the words below are a row.
    for (note, key) in [("‸Rest.", "backspace"), ("‸Rest.", "ctrl-backspace")] {
        let note = format!("| A |\n| --- |\n| b |\n\n{note}");
        bench.set(&note.replacen("\n\n", "\n\n\n", 1));
        bench.press("backspace");
        bench.expect(&note);
        bench.press(key);
        bench.expect(&note);
        assert!(bench.shows_text(UNDER_TABLE), "{key}");
    }
    // A heading ends the table.
    bench.set("| A |\n| --- |\n| b |\n‸\n## Elm");
    bench.press("delete");
    bench.expect_words("| A |\n| --- |\n| b |\n## Elm");
    // Paragraphs without a mark stay, and no words speak of one.
    bench.set("«ash\n\nelm»");
    bench.press("ctrl-0");
    bench.expect("«ash\n\nelm»");
    assert!(!bench.shows_text(super::keys::KEEPS_MARK));
    // The reason names the number of the heading, or the lines around it.
    let (number, mark) = (super::keys::KEEPS_NUMBER, super::keys::KEEPS_MARK);
    for (note, why, other) in [
        ("1. Gate\n\n## 3. Va‸ult", number, mark),
        ("1. Gate\n\n## «3. Vault»", number, mark),
        ("«## 1. Gate\n\n## 3. Vault»", number, mark),
        ("- ‸ash\n| A |\n| --- |\n| a | b |", mark, number),
    ] {
        bench.set(note);
        bench.press("ctrl-0");
        bench.expect(note);
        assert!(bench.shows_text(why) && !bench.shows_text(other), "{note}");
    }
    // An item does not leave its level when a paragraph below would go into it.
    bench.set("- ash\n  - b‸irch\n\n  tail");
    bench.press("shift-tab");
    bench.expect("- ash\n  - b‸irch\n\n  tail");
    assert!(bench.shows_text(super::keys::KEEPS_LEVEL));
    bench.capture("note-editor__13-item-keeps-its-level__1200x800");
    bench.set("«Ash\n\nElm»");
    bench.press("ctrl-b");
    assert!(bench.shows_text(NO_STYLE));
    // The same keys in the note's Markdown source. An indent that waits ends with the view.
    bench.set("- ash\n- ‸");
    bench.press("tab ctrl-e backspace");
    bench.expect("- ash\n-‸");
    bench.keys(&[
        ("- ash\n- ‸", "tab backspace", "- ash\n-‸"),
        ("- [x] Oaks‸", "enter", "- [x] Oaks\n- [ ] ‸"),
        ("- ash\n- b‸irch", "tab", "- ash\n  - b‸irch"),
        ("A «word» here", "ctrl-b", "A **«word»** here"),
        ("Ash\n\n‸Elm", "backspace", "Ash\n‸Elm"),
        ("- ‸Elm", "backspace", "-‸Elm"),
        ("- El‸m", "home", "‸- Elm"),
    ]);
}

/// What the DM types is what the note shows and what the file gets.
#[test]
fn typed_words_are_the_block_that_they_look_like() {
    let mut bench = Bench::new("note-typing");
    let table = "| A |\n| --- |\n| b |\n";
    for (before, keys, typed, after) in [
        // Words under a list, a quote or a table are a paragraph; a new mark goes on with it.
        ("- ash\n‸\nFir", "", "Elm", "- ash\n\nElm‸\n\nFir"),
        ("- ash\n\n  fir\n‸", "", "Elm", "- ash\n\n  fir\n\nElm‸"),
        ("> ash\n‸", "", "Elm", "> ash\n\nElm‸"),
        ("1. ash\n‸", "", "2. elm", "1. ash\n2. elm‸"),
        ("- ash\n  ‸", "", "elm", "- ash\n  elm‸"),
        // Blanks on the line change nothing.
        ("- ash\n‸  ", "", "Elm", "- ash\n\nElm‸  "),
        ("> ash\n  ‸", "", "Elm", "> ash\n\nElm‸"),
        ("> ash\n\t‸", "", "Elm", "> ash\n\nElm‸"),
        (
            "1. ash\n2. ‸\n3. fir",
            "tab",
            "elm",
            "1. ash\n   1. elm‸\n2. fir",
        ),
        ("> ash‸", "enter", "elm", "> ash\n> elm‸"),
        (&format!("{table}‸"), "", "Elm", &format!("{table}\nElm‸")),
        (&format!("{table}‸"), "", "| c", &format!("{table}| c‸")),
        ("- ash‸", "shift-enter", "elm", "- ash\nelm‸"),
        (
            "- ash‸",
            "shift-enter ctrl-e ctrl-e",
            "elm",
            "- ash\n\nelm‸",
        ),
        // Tab moves a new item in at once. Markdown has it there with its first letter.
        ("- ash\n- ‸", "tab", "elm", "- ash\n  - elm‸"),
        ("- ash\n- ‸", "tab", " elm", "- ash\n  - elm‸"),
        ("- ash\n- ‸", "tab backspace", "elm", "- ash\n- elm‸"),
        ("> - ash\n> - ‸", "tab", "elm", "> - ash\n>   - elm‸"),
        // Its first letters can be marks too.
        ("- ash\n- ‸", "tab", "-5 to hit", "- ash\n  - -5 to hit‸"),
        (
            "- ash\n- ‸",
            "tab",
            "**Elm** oak",
            "- ash\n  - **Elm** oak‸",
        ),
        // A mark over words on one line goes around them, and they stay selected.
        ("Go «far» now", "", "**", "Go **«far»** now"),
        ("Go «far » now", "", "_", "Go _«far»_  now"),
        ("Go «far» now", "", "\"", "Go \"«far»\" now"),
        ("Go «far» now", "", "(", "Go («far») now"),
        ("See [[«Ford»]] now", "", "\"", "See \"«[[Ford]]»\" now"),
        // It never goes around other words than the selected ones.
        ("«Go **red» dragon**", "", "\"", "\"«Go **red»\" dragon**"),
    ] {
        bench.set(before);
        if !keys.is_empty() {
            bench.press(keys);
        }
        for letter in typed.chars() {
            bench.type_text(letter.encode_utf8(&mut [0; 4]));
        }
        assert_eq!(bench.marked(), after, "{keys} {typed} on {before:?}");
        while bench.draft.borrow().steps().0 > 0 {
            bench.press("ctrl-z");
        }
        assert_eq!(bench.marked(), before, "Undo of {keys} {typed}");
    }
    // A pasted line that is a part of the block goes on with it, also after blanks.
    for (before, pasted, after) in [
        (
            &*format!("{table}  ‸"),
            "| c |",
            &*format!("{table}  | c |‸"),
        ),
        ("> ash\n‸  ", "> elm", "> ash\n> elm‸  "),
    ] {
        bench.set(before);
        bench.clip(pasted.to_owned());
        bench.press("ctrl-v");
        assert_eq!(bench.marked(), after, "paste on {before:?}");
    }
    // A mark that cannot go around them never takes their place, and the editor says why.
    for (before, mark, why) in [
        ("«Go **red» dragon**", "_", KEEPS_WORDS),
        ("«Go\n\nfar» now", "_", NO_STYLE),
        ("«Red %%secret%% Dragon»", "*", HIDDEN_WORDS),
        ("Cast «Fly»(self) at dawn", "[", KEEPS_WORDS),
    ] {
        bench.set(before);
        bench.type_text(mark);
        assert_eq!(bench.marked(), before, "{mark} changes nothing");
        assert!(bench.shows_text(why), "{mark} on {before:?} says {why}");
    }
    bench.press("backspace");
    bench.expect("Cast ‸(self) at dawn");
    // A new item that Tab moved in is drawn there at once.
    bench.set("1. ash\n2. ‸");
    let at = bench.at(10).x;
    bench.press("tab");
    assert!(bench.at(10).x > at, "the item is drawn one level in");
    bench.capture("note-editor__12-tab-on-new-item__1200x800");
    // The reason of a refusal shows in place of the style that waits for a letter.
    bench.set("| Post |\n| --- |\n| Gate |\n\n‸Rest.");
    bench.press("ctrl-b");
    assert!(bench.shows_text("Bold"));
    bench.press("backspace");
    assert!(bench.shows_text(UNDER_TABLE));
}

#[test]
fn keys_move_over_the_whole_note() {
    let mut bench = Bench::new("note-moves");
    let table = "Ash\n\n| Post | Watch |\n| --- | --- |\n| East | Late |\n\nElm";
    bench.keys(&[
        // The formatted view has no place in front of the mark of an item.
        ("- Raven‸\n- Larks", "right", "- Raven\n- ‸Larks"),
        ("- Raven\n- ‸Larks", "left", "- Raven‸\n- Larks"),
        ("Ash\n- [ ] Lar‸ks", "shift-home", "Ash\n- [ ] «Lar»ks"),
        (
            "Raven rook‸\n\nLarks wren",
            "ctrl-right",
            "Raven rook\n\nLarks‸ wren",
        ),
        (
            "Raven rook\n\n‸Larks wren",
            "ctrl-left",
            "Raven ‸rook\n\nLarks wren",
        ),
        ("Rav‸en\n\nLarks wren", "home", "‸Raven\n\nLarks wren"),
        ("Rav‸en\n\nLarks wren", "end", "Raven‸\n\nLarks wren"),
        ("Rav‸en\n\nLarks wren", "ctrl-end", "Raven\n\nLarks wren‸"),
        ("Raven\n\nLar‸ks", "ctrl-home", "‸Raven\n\nLarks"),
        (
            "Rave‸n\n\nLarks",
            "shift-right shift-right shift-right",
            "Rave«n\n\n»Larks",
        ),
        ("Rav‸en\n\nLarks", "ctrl-shift-end", "Rav«en\n\nLarks»"),
        ("Rav‸en\n\nLarks", "ctrl-a", "«Raven\n\nLarks»"),
        // Up and Down keep the column over a short row and over other blocks.
        (
            "Birch gro‸ve\nAsh\n\nBirch grove",
            "down down down",
            "Birch grove\nAsh\n\nBirch gro‸ve",
        ),
        (
            "Birch grove\nAsh\n\nBirch gro‸ve",
            "up up up",
            "Birch gro‸ve\nAsh\n\nBirch grove",
        ),
        (
            "Birch ‸grove\n\nBirch grove",
            "shift-down shift-down",
            "Birch «grove\n\nBirch »grove",
        ),
        // Over drawn blocks a pair of marks and the row of a table go as one, both ways.
        (
            "Ash‸\n\n**Elm** fir",
            "shift-right shift-right shift-right",
            "Ash«\n\n**Elm**» fir",
        ),
        (
            "Ash‸\n\n**Elm** fir",
            "shift-right shift-right shift-right shift-left",
            "Ash«\n\n»**Elm** fir",
        ),
        (
            "Ash\n\nElm‸",
            "shift-home shift-left shift-left ctrl-shift-left",
            "«Ash\n\nElm»",
        ),
        ("- ash\n- ‸elm\n\nFir", "ctrl-a", "«- ash\n- elm\n\nFir»"),
    ]);
    // An empty section has a line to write on, both ways, and the next step goes on from it.
    let npc = "## Look\n\n## Voice\n\n## Log\n";
    for (from, keys, words) in [
        ("Look", "down", "## Look\n\nTall.\n\n## Voice"),
        ("Voice", "up", "## Look\n\nTall.\n\n## Voice"),
        ("Look", "down down down", "## Voice\n\nTall.\n\n## Log"),
        ("Log", "down", "## Log\n\nTall."),
    ] {
        bench.set(&npc.replace(from, &format!("‸{from}")));
        bench.press(keys);
        bench.expect_words(npc);
        bench.type_text("Tall.");
        let now = bench.words();
        assert!(now.contains(words), "{from} {keys}: {now:?}");
    }
    // From selected words Down goes on below the last one.
    bench.set("«## Look\n\n## Voice»\n\n## Log\n");
    bench.press("down");
    bench.type_text("Tall.");
    bench.expect_words("## Look\n\n## Voice\n\nTall.\n\n## Log\n");
    // Down goes into a table and out of it, one row at a time.
    bench.set(&format!("‸{table}"));
    let mut cells = Vec::new();
    for _ in 0..6 {
        bench.press("down");
        cells.push(bench.cell());
    }
    assert!(
        cells.contains(&Some((0, 0))) && cells.contains(&Some((1, 0))),
        "{cells:?}"
    );
    assert_eq!(
        (bench.cell(), bench.selection().start),
        (None, table.len() - 3)
    );
    // A step back comes to the same byte, also where a mark at rest shares its place.
    for (word, keys) in [("noon", "up down"), ("all", "down up")] {
        let note = "## Road\n\n> Tea at **noon** for *all* of us\n\n- Ash trees stand here";
        let at = note.find(word).unwrap();
        bench.set(&mark(note, at..at));
        bench.press(keys);
        assert_eq!(bench.selection(), at..at, "{keys} in {word}");
    }
    // Every letter of a note is reached by the arrows, both ways, and no byte changes.
    let note = &NOTE[..NOTE.find("## Later").unwrap()];
    for (start, keys) in [(0, ["right", "down"]), (note.len(), ["left", "up"])] {
        for key in keys {
            bench.set(&mark(note, start..start));
            let mut last = start;
            loop {
                bench.press(key);
                let now = bench.selection().start;
                if now == last {
                    break;
                }
                assert_eq!(now > last, start == 0, "{key} goes on from {last} to {now}");
                last = now;
            }
            let end = note.len() - start;
            // Up stops on the first row, Left before the first letter.
            let row = [("up", 20), ("left", 2)]
                .iter()
                .find(|(name, _)| *name == key)
                .map_or(0, |(_, n)| *n);
            assert!(
                last.abs_diff(end) <= row,
                "{key} stops at {last}, not {end}"
            );
            bench.expect_words(note);
        }
    }
}

/// Any keys in any order: the draft has every word, Undo goes back to the first words and Redo
/// to the last.
#[test]
fn no_run_of_keys_loses_a_word() {
    let mut bench = Bench::new("note-walk");
    let keys = [
        "left",
        "right",
        "up",
        "down",
        "home",
        "end",
        "ctrl-left",
        "ctrl-right",
        "shift-left",
        "shift-right",
        "shift-down",
        "enter",
        "shift-enter",
        "backspace",
        "delete",
        "tab",
        "shift-tab",
        "ctrl-b",
        "ctrl-i",
        "ctrl-e",
        "ctrl-z",
        "ctrl-y",
        "ctrl-x",
        "ctrl-v",
        "ctrl-end",
    ];
    for seed in 1..=6_u64 {
        let mut random = seed;
        let mut next = |below: usize| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (random >> 33) as usize % below
        };
        let at = NOTE.floor_char_boundary(next(NOTE.len()));
        bench.set(&mark(NOTE, at..at));
        let mut done = Vec::new();
        for _ in 0..70 {
            if next(3) == 0 {
                let letter = ["a", "é", "漢", " ", "*", "-", "|"][next(7)];
                bench.type_text(letter);
                done.push(letter);
            } else {
                let key = keys[next(keys.len())];
                bench.press(key);
                done.push(key);
                if !bench.focused() {
                    let note = bench.note.clone();
                    bench.update(move |_, window, cx| note.focus(window, cx));
                }
            }
            let words = bench.inspect(|cx| bench.note.read(cx).words.to_string());
            assert_eq!(
                words,
                bench.draft.borrow().as_str(),
                "seed {seed}: {done:?}"
            );
        }
        while bench.draft.borrow().steps().1 > 0 {
            bench.press("ctrl-y");
        }
        let last = bench.words();
        while bench.draft.borrow().steps().0 > 0 {
            bench.press("ctrl-z");
        }
        assert_eq!(
            bench.words(),
            NOTE,
            "seed {seed}: Undo to the start: {done:?}"
        );
        while bench.draft.borrow().steps().1 > 0 {
            bench.press("ctrl-y");
        }
        assert_eq!(
            bench.words(),
            last,
            "seed {seed}: Redo to the end: {done:?}"
        );
    }
}

#[test]
fn undo_goes_back_to_its_block() {
    let mut bench = Bench::new("note-undo");
    let tonight = NOTE.find("Tonight").unwrap() + 7;
    bench.set(&mark(NOTE, tonight..tonight));
    bench.type_text("!");
    let feed = bench.of("Feed");
    bench.select(feed..feed, false);
    bench.type_text("Q");
    let typed = bench.words();
    bench.press("ctrl-z ctrl-z");
    bench.expect(&mark(NOTE, tonight..tonight));
    // Source and back keeps the place, the words and the history.
    bench.press("ctrl-e");
    assert!(bench.inspect(|cx| bench.note.is_source(cx)));
    bench.press("ctrl-e");
    bench.expect(&mark(NOTE, tonight..tonight));
    bench.press("ctrl-y ctrl-y");
    bench.expect_words(&typed);
    // The same words over the selected ones are a step of their own.
    bench.set("A‸");
    bench.type_text(" gate");
    bench.select(2..6, false);
    bench.clip(ClipboardItem::new_string("gate".into()));
    bench.press("ctrl-shift-v");
    bench.expect("A gate‸");
    bench.press("ctrl-z");
    bench.expect("A «gate»");
    bench.press("ctrl-z");
    bench.expect("A‸");
    // The page's own write is one step; words from the file end the history.
    bench.set("Raven‸.");
    bench.write("Raven[[Lake]]‸.");
    let note = bench.note.clone();
    bench.update(move |_, window, cx| note.focus(window, cx));
    bench.press("ctrl-z");
    bench.expect_words("Raven.");
    bench.press("ctrl-y");
    bench.expect("Raven[[Lake]]‸.");
    bench.load("From disk.\n");
    bench.press("ctrl-z");
    bench.expect_words("From disk.\n");
    // Another view wrote first: this edit is carried to the words now.
    bench.set("Ash‸ elm");
    let _ = bench.draft.borrow_mut().own_words("Oak. Ash elm", None);
    bench.type_text("en");
    bench.expect_words("Oak. Ashen elm");
}

/// A key and its Undo only change the wrapping of one line, also after a final newline.
#[test]
fn typing_at_the_end_of_a_long_paragraph() {
    let mut bench = Bench::new("note-long-paragraph");
    let wrapped = |bench: &Bench| {
        bench.inspect(|cx| {
            let input = bench.note.input(cx);
            let map = input.read(cx).display_map();
            (map.rewrapped_lines(), map.buffer_line_count())
        })
    };
    for lines in [200, 2_000] {
        let text = (1..=lines)
            .map(|n| format!("On watch {n} the party crossed the ford."))
            .collect::<Vec<_>>()
            .join("\n");
        for end in ["", "\n"] {
            let note = format!("{text}{end}");
            bench.set(&format!("{note}‸"));
            let covered = kit::markdown::COVERED_ROWS.get();
            let before = wrapped(&bench).0;
            bench.type_text("Q");
            bench.expect(&format!("{note}Q‸"));
            let (after, total) = wrapped(&bench);
            let typed = after - before;
            assert_eq!(total, lines + end.len());
            assert_eq!(typed, 1, "typing rewrapped {typed} of {total} lines");
            bench.inspect(|cx| {
                let input = bench.note.input(cx);
                let field = input.read(cx);
                let height = bench.note.scroll(cx).bounds().size.height;
                let fits = (height / field.line_height().unwrap()).ceil() as usize;
                let drawn = field.visible_row_range().unwrap();
                assert!(drawn.contains(&(total - 1)));
                assert!(
                    drawn.len() <= fits + 4,
                    "laid out {drawn:?} of {total} lines for {fits} rows"
                );
                assert!(field.row_bounds(total - 1).is_some());
                assert!(field.row_bounds(0).is_none());
            });
            bench.press("ctrl-z");
            bench.expect(&format!("{note}‸"));
            let undone = wrapped(&bench).0 - after;
            assert_eq!(undone, 1, "Undo rewrapped {undone} of {total} lines");
            assert_eq!(
                kit::markdown::COVERED_ROWS.get(),
                covered,
                "measured the closed paragraph under the text area"
            );
        }
    }
}

#[test]
fn a_still_frame_reads_no_note() {
    let mut bench = linked("note-still", 1200., 800.);
    let words = format!("At ‸\n\n{}", "## Road\n\nDry.\n\n".repeat(40));
    bench.set(&words);
    for (line, _) in words.replace('‸', "").match_indices("## ") {
        bench.select(line..line, false);
        bench.press("ctrl-shift-[");
    }
    bench.select(3..3, false);
    bench.type_text("/gen");
    let still = |bench: &mut Bench| bench.frame_work(3, || READS.get());
    assert_eq!(still(&mut bench), 0, "the command list is open");
    bench.press("enter escape");
    assert!(bench.has_target("Resume NPC"));
    assert_eq!(
        still(&mut bench),
        0,
        "an NPC waits, and sections are folded"
    );
    // A caret in a place that takes no link blocks the button.
    let before = READS.get();
    bench.set("`co‸de` here");
    assert!(READS.get() > before);
}

/// The composed letters stay where the DM composed them, whatever comes next.
#[test]
fn a_composition_lands_where_it_was_composed() {
    let mut bench = Bench::new("note-compose");
    for (before, key, after) in [
        ("- ash\n- ‸fir", "left", "- ash\n- ‸かfir"),
        ("- ash‸\n- fir", "right", "- ashか\n- ‸fir"),
        ("Birch\n\nAl‸der", "home", "Birch\n\n‸Alかder"),
        ("Birch\n\nAl‸der", "ctrl-e", "Birch\n\nAlか‸der"),
        ("- ash\n- fir‸", "tab", "- ash\n  - firか‸"),
        ("Bir‸ch", "pageup", "Birか‸ch"),
        ("a‸b", "ctrl-v", "aかX‸b"),
    ] {
        bench.clip(ClipboardItem::new_string("X".into()));
        bench.set(before);
        bench.compose("か");
        bench.press(key);
        assert_eq!(bench.marked(), after, "{key} on {before:?}");
        if key == "ctrl-e" {
            bench.press(key);
        }
    }
    // Bold waits: the composition goes on and its letters land.
    bench.set("- fir‸");
    bench.compose("ふ");
    bench.press("ctrl-b");
    bench.commit("舟");
    bench.expect("- fir舟‸");
    // A press elsewhere, in the open block and in another one.
    for word in ["Birch", "Alder"] {
        bench.set("Birch gro‸ve\n\nAlder");
        bench.compose("か");
        bench.click_word(word);
        bench.type_text("X");
        let words = "Birch groかve\n\nAlder".replace(word, &format!("X{word}"));
        bench.expect_words(&words);
    }
    // A cancelled composition gives back the words that it covered.
    bench.set("The «ash» fell");
    bench.compose("か");
    bench.compose("");
    bench.expect("The «ash» fell");
    // In place of the whole of a long note, then back.
    let words = "Road to the ford.\n\n".repeat(300);
    bench.set(&mark(&words, 0..words.len()));
    bench.compose("ふ");
    bench.commit("舟");
    bench.expect("舟‸");
    bench.press("ctrl-z");
    bench.expect_words(&words);
}

#[test]
fn copy_cut_and_paste() {
    let mut bench = Bench::new("note-paste");
    let url = "https://example.com/gate";
    let page = "<h2>Gate</h2><p>Visit <strong>the gate</strong> or <a href=\"https://example.com/keeper\">ask a keeper</a>.</p><ul><li>Knock</li></ul>";
    let anchor = format!("<a href=\"{url}\">{url}</a>");
    // The clipboard, the note, the key, the note after it. Each paste is one step back.
    for (text, html, before, key, after) in [
        ("Oak", "", "An ‸ash", "ctrl-v", "An Oak‸ash"),
        ("Oak\r\nElm", "", "An ‸ash", "ctrl-v", "An Oak\nElm‸ash"),
        (
            "Oak",
            "<b>Oak</b>",
            "Birch and ‸",
            "ctrl-v",
            "Birch and **Oak**‸",
        ),
        (
            "Oak",
            "<b>Oak</b>",
            "Birch and ‸",
            "ctrl-shift-v",
            "Birch and Oak‸",
        ),
        (
            url,
            "",
            "The «gate» shut",
            "ctrl-v",
            "The [gate](https://example.com/gate)‸ shut",
        ),
        (
            url,
            &anchor,
            "The «gate» shut",
            "ctrl-v",
            "The [gate](https://example.com/gate)‸ shut",
        ),
        (
            url,
            "",
            "The «gate» shut",
            "ctrl-shift-v",
            "The https://example.com/gate‸ shut",
        ),
        (
            "Gate",
            page,
            "«Old»",
            "ctrl-v",
            "## Gate\n\nVisit **the gate** or [ask a keeper](https://example.com/keeper).\n\n*   Knock‸",
        ),
        ("Gate", page, "«Old»", "ctrl-shift-v", "Gate‸"),
        ("*", "", "«Old»", "ctrl-v", "*‸"),
        // A style waits for typed words only. An indent takes all that is pasted.
        ("Oak", "", "An ‸ash", "ctrl-b ctrl-v", "An Oak‸ash"),
        (
            "elm\n- fir",
            "",
            "- ash\n- ‸",
            "tab ctrl-v",
            "- ash\n  - elm\n  - fir‸",
        ),
        (
            "elm\n- fir",
            "",
            "- ash\n  - oak\n  - ‸",
            "tab ctrl-shift-v",
            "- ash\n  - oak\n    - elm\n    - fir‸",
        ),
    ] {
        bench.clip(match html {
            "" => ClipboardItem::new_string(text.to_owned()),
            html => rich(text, html),
        });
        bench.set(before);
        bench.press(key);
        assert_eq!(bench.marked(), after, "{key} of {text:?} {html:?}");
        bench.press("ctrl-z");
        bench.expect(before);
    }
    // An address that cannot link the selected words changes nothing, and the editor says why.
    bench.clip(ClipboardItem::new_string(url.into()));
    let before = "One «two\n\nthree» four";
    bench.set(before);
    bench.press("ctrl-v");
    bench.expect(before);
    assert!(bench.shows_text(NO_STYLE));
    bench.press("ctrl-shift-v");
    bench.expect("One https://example.com/gate‸ four");
    // A paste right after typed words is a step of its own.
    bench.clip(ClipboardItem::new_string("Oak".into()));
    bench.set("‸");
    bench.type_text("Old");
    bench.press("ctrl-shift-v ctrl-z");
    bench.expect("Old‸");
    // Pasted words stay out of a style that the DM ended.
    bench.clip(ClipboardItem::new_string(", then".into()));
    for key in ["ctrl-v", "ctrl-shift-v"] {
        bench.set("‸");
        bench.press("ctrl-b");
        bench.type_text("Ash");
        bench.press("ctrl-b");
        bench.press(key);
        bench.expect("**Ash**, then‸");
        bench.press("ctrl-z");
        bench.expect_words("**Ash**");
    }
    // Copied words keep their style and their link in another place.
    bench.set("See **«the ford»** now");
    bench.press("ctrl-c");
    bench.expect_clipboard("the ford", "a plain field gets the words");
    bench.set("At ‸");
    bench.press("ctrl-v");
    bench.expect_words("At **the ford**");
    bench.set("«See **the ford**\n\n- now»\n");
    bench.press("ctrl-x");
    bench.expect_clipboard("See **the ford**\n\n- now", "a cut takes the Markdown");
    bench.press("ctrl-v");
    bench.expect_words("See **the ford**\n\n- now\n");
    // The page pastes for a note that no control has the keyboard over.
    bench.set("Ash‸");
    bench.clip(ClipboardItem::new_string(" elm\r\n".into()));
    let note = bench.note.clone();
    bench.update(move |_, window, cx| {
        note.paste_from_page(cx.read_from_clipboard(), window, cx);
    });
    bench.expect_words("Ash elm\n");
    // Words pasted into an item that Tab moved in keep their own numbers.
    bench.set("1. History\n2. ‸");
    bench.press("tab");
    bench.clip(ClipboardItem::new_string(
        "The gates opened\n1998. That was the year.".into(),
    ));
    bench.press("ctrl-v");
    let pasted = "1. History\n   1. The gates opened\n   1998. That was the year.‸";
    bench.expect(pasted);
    bench.press("ctrl-z");
    bench.expect_words("1. History\n2. ");
    bench.press("ctrl-shift-z");
    bench.expect(pasted);
}

#[test]
fn the_pointer_places_selects_and_drags() {
    let mut bench = Bench::new("note-pointer");
    let words = "Ash and elm grow here.\n\n- [ ] Pay the ferryman\n- Oats and hay\n\n> The river is high.\n\nLast words.";
    bench.load(words);
    assert!(!bench.focused());
    // The first press in a note, left of its words, is on the row there.
    let oats = bench.of("Oats");
    let left = bench.expect_bounds("Note editor", "the frame").left() + px(3.);
    let y = bench.at(oats).y;
    bench.click_at(point(left, y));
    assert_eq!(bench.selection(), oats..oats);
    let mut bench = Bench::new("note-pointer-drag");
    bench.load(words);
    // Letters typed in a drag, from a note at rest or beside an open block, replace all of it.
    let (from, high) = (bench.of("and elm"), bench.of("high"));
    for (open, letter) in [("", "Q"), ("elm", "Q"), ("Last", "Q"), ("elm", "か")] {
        if !open.is_empty() {
            bench.click_word(open);
        }
        let (a, b) = (bench.at(from), bench.at(high));
        bench.hold_and_move(a, b);
        assert!(bench.dragged());
        match letter {
            "Q" => bench.type_text(letter),
            letter => {
                bench.compose("k");
                bench.commit(letter);
            }
        }
        assert!(!bench.dragged());
        bench.release(b);
        bench.expect_words(&format!("Ash {letter}high.\n\nLast words."));
        bench.press("ctrl-z");
        bench.expect(&mark(words, from..high));
    }
    // A press puts the caret on the letter, and typing goes there.
    for word in ["elm", "Oats", "river", "Last"] {
        bench.click_word(word);
        bench.type_text("Q");
        bench.expect_words(&words.replace(word, &format!("Q{word}")));
        bench.press("ctrl-z");
    }
    bench.expect_words(words);
    // A press beside a row goes to the row: left of it to its start, right of it to its end.
    let frame = bench.expect_bounds("Note editor", "the frame");
    for row in [
        "Ash and elm grow here.",
        "Pay the ferryman",
        "Oats and hay",
        "The river is high.",
        "Last words.",
    ] {
        let start = bench.of(row);
        let y = bench.at(start).y;
        for (x, at) in [
            (frame.left() + px(3.), start),
            (frame.right() - px(3.), start + row.len()),
        ] {
            bench.click_word("Last");
            bench.click_at(point(x, y));
            assert_eq!(bench.selection(), at..at, "beside {row:?} at {x}");
        }
    }
    // Below the last block: the end of the note.
    bench.click_at(point(frame.center().x, frame.bottom() - px(20.)));
    assert_eq!(bench.selection(), words.len()..words.len());
    // Two presses select the word, three the paragraph, Shift extends.
    let elm = bench.of("elm");
    let at = bench.at(elm + 1);
    bench.click_at_count(at, 1);
    bench.click_at_count(at, 2);
    assert_eq!(&words[bench.selection()], "elm");
    bench.click_at_count(at, 3);
    assert_eq!(&words[bench.selection()], "Ash and elm grow here.");
    bench.click_word("Ash");
    let hay = bench.of("hay");
    let to = bench.at(hay);
    bench.click_at_with(to, Modifiers::shift());
    assert_eq!(bench.selection(), 0..hay);
    // A drag selects over blocks, both ways, and a letter replaces it all.
    let (from, high) = (bench.of("and elm"), bench.of("high"));
    for (start, end) in [(from, high), (high, from)] {
        bench.click_word("Last");
        let (a, b) = (bench.at(start), bench.at(end));
        bench.drag(a, b);
        assert_eq!(bench.selection(), from..high);
        assert_eq!(
            bench.inspect(|cx| bench.note.read(cx).reversed),
            start > end
        );
        assert!(bench.focused());
    }
    bench.type_text("Q");
    bench.expect_words("Ash Qhigh.\n\nLast words.");
    bench.press("ctrl-z");
    bench.expect_words(words);
    bench.click_word("Last"); // A task box ticks, and one Undo clears it.
    bench.click("Open task: Pay the ferryman");
    bench.expect_words(&words.replace("[ ]", "[x]"));
    bench.press("ctrl-z");
    bench.expect_words(words);
    // The file already has the tick: the box on screen changes nothing.
    let ticked = words.replace("[ ]", "[x]");
    bench.draft.borrow_mut().act(&ticked);
    bench.click("Open task: Pay the ferryman");
    bench.expect_words(&ticked);
    // A selection over blocks changes no block: the page stays as it is, for each way to make it.
    bench.load(words);
    bench.click_word("Last");
    let rows = ["Pay", "Oats", "river", "Last"].map(|word| bench.of(word));
    let drawn = rows.map(|at| bench.at(at));
    let (from, high) = (bench.of("and elm"), bench.of("high"));
    let (a, b) = (bench.at(from), bench.at(high));
    bench.drag(a, b);
    assert_eq!(rows.map(|at| bench.at(at)), drawn, "after a drag");
    let picture = bench.capture_pixels("note-editor__20-selection__1200x800");
    let edge = crate::gui::theme::colors().accent_fill;
    let around = |at: Point<Pixels>| {
        let inset = point(px(3.), px(4.));
        Bounds::from_corners(at - inset, at + inset)
    };
    assert!(
        bench.paints(&picture, around(a), edge),
        "the start is marked"
    );
    let quote = bench.of("The river");
    let join = bench.at(quote);
    assert!(
        !bench.paints(&picture, around(join), edge),
        "a change of paragraph adds no mark"
    );
    // Its menu keeps it, and acts on all of it.
    let hay = bench.of("hay");
    bench.right("Oats");
    assert!(bench.has_target("Cut") && bench.has_target("Heading 1"));
    assert_eq!(bench.selection(), from..high);
    bench.click("Cut");
    bench.expect_words("Ash high.\n\nLast words.");
    bench.press("ctrl-z");
    bench.expect(&mark(words, from..high));
    bench.press("ctrl-a");
    assert_eq!(bench.selection(), 0..words.len());
    assert_eq!(rows.map(|at| bench.at(at)), drawn, "after Ctrl+A");
    bench.click_word("Ash");
    let at = bench.at(hay);
    bench.click_at_with(at, Modifiers::shift());
    assert_eq!(rows.map(|at| bench.at(at)), drawn, "after Shift+click");
    bench.press("shift-down");
    assert_eq!(rows.map(|at| bench.at(at)), drawn, "after Shift+Down");
    // The menu turns a line into a heading and back.
    bench.click_word("Last");
    bench.right("Last");
    // The first act has the keyboard, not the level of the line.
    bench.expect_focus("Paste");
    bench.capture("note-editor__21-turn-into__1200x800");
    bench.click("Heading 2");
    bench.expect_words(&words.replace("Last", "## Last"));
    bench.right("Last");
    bench.click("Plain text");
    bench.expect_words(words);
    // A press in the note takes the keyboard from another control.
    bench.click("Next control");
    assert!(!bench.focused());
    bench.click_word("Last");
    assert!(bench.focused());
    // The text area of an empty line beside a heading is higher than its row. A point in the rows
    // beside it is theirs: for a press, a drag and a task box.
    let up = point(px(0.), px(6.));
    for next in ["Elm", "- Elm", "> Elm", "> [!warning] Ice"] {
        let words = format!("## Road\n\n{next}");
        for (word, by) in [("Road", up), ("Ice", -up), ("Elm", -up)] {
            if let Some(at) = words.find(word) {
                bench.set(&mark(&words, 8..8));
                let at = bench.at(at) + by;
                bench.click_at(at);
                bench.type_text("Q");
                bench.expect_words(&words.replace(word, &format!("Q{word}")));
            }
        }
    }
    bench.set("## Road\n‸\n- [ ] Elm grove");
    let (elm, grove) = (bench.of("Elm"), bench.of("grove"));
    let (from, to) = (bench.at(elm) - up, bench.at(grove) - up);
    bench.drag(from, to);
    assert_eq!(bench.selection(), elm..grove);
    bench.select(8..8, false);
    let task = bench.expect_bounds("Open task: Elm grove", "the task's box");
    bench.click_at(point(task.center().x, task.top() + px(3.)));
    bench.expect("## Road\n‸\n- [x] Elm grove");
    // The rows keep their heights until the release, also the line that an edit left empty.
    bench.set("## Road\nx‸\n- Elm grove\n- Oak grove");
    bench.press("backspace");
    let (elm, grove, oak) = (bench.of("Elm"), bench.of("grove"), bench.of("Oak"));
    let (from, to, row) = (bench.at(elm), bench.at(grove), bench.at(oak));
    bench.hold_and_move(from, to);
    assert_eq!((bench.selection(), bench.at(oak)), (elm..grove, row));
    bench.release(to);
    assert_eq!(bench.selection(), elm..grove);
    // The pointer on one line of a roll fills the other line too.
    use crate::content::dice_text::{D20, RollLink};
    let label = "the long climb over the wet wall behind the old mill at the end of the night";
    let roll = RollLink::d20(D20::Check, 6, "Climb").markdown(label);
    let mut bench = Bench::new("note-roll-lines");
    bench.load(&format!("Roll {roll} now."));
    let from = bench.of(label);
    let first = bench.at(from);
    let mut letters = from..from + label.len();
    let second = letters.find(|at| bench.at(*at).y > first.y).unwrap();
    // The fill starts a little before the first letter.
    let lines = [first, bench.at(second)].map(|line| line - point(px(2.), px(0.)));
    for on in lines {
        bench.pointer_batch(vec![pointer::hover(on + point(px(20.), px(0.)))]);
        let picture = bench.screenshot();
        for line in lines {
            let fill = crate::gui::theme::colors().raised_hover;
            assert!(
                bench.has_ink(&picture, line, fill),
                "{line:?} with the pointer on {on:?}"
            );
        }
    }
}

#[test]
fn the_caret_stays_in_view() {
    let mut bench = Bench::new("note-view");
    let long: String = (0..400)
        .map(|n| format!("Line {n} of the note.\n\n"))
        .collect();
    let far = long.find("Line 350").unwrap();
    let in_view = |bench: &mut Bench| {
        let frame = bench.inspect(|cx| bench.note.scroll(cx).bounds());
        let caret = bench.inspect(|cx| bench.note.caret_bounds(cx));
        caret.is_some_and(|b| b.top() >= frame.top() && b.bottom() <= frame.bottom())
    };
    bench.set(&mark(&long, far..far));
    assert!(in_view(&mut bench), "a caret far below comes into view");
    for _ in 0..30 {
        bench.press("down");
        assert!(in_view(&mut bench), "Down keeps it in view");
    }
    // A second click after a scroll is a first click on the words there now.
    let line = bench.selection().start;
    let at = bench.at(line);
    bench.click_at_count(at, 1);
    let back = gpui::ScrollDelta::Pixels(point(px(0.), px(210.)));
    bench.scroll(at, back, Modifiers::default());
    let note = bench.note.clone();
    let there = stop_under(&mut bench, &note, at);
    bench.click_at_count(at, 2);
    assert_eq!(bench.selection(), there..there);
    // The wheel moves away from it, and it stays away until the next key.
    let middle = bench.expect_bounds("Note editor", "the frame").center();
    let up = gpui::ScrollDelta::Pixels(point(px(0.), px(900.)));
    bench.scroll(middle, up, Modifiers::default());
    bench.update(|_, _, cx| cx.notify());
    assert!(!in_view(&mut bench));
    bench.press("right");
    assert!(in_view(&mut bench));
    // PageUp and PageDown take the caret with the page, in its column.
    let offset = |bench: &mut Bench| bench.inspect(|cx| bench.note.scroll(cx).offset().y);
    let caret = |bench: &mut Bench| {
        let drawn = bench.inspect(|cx| bench.note.caret_bounds(cx));
        drawn.expect("the caret is drawn").center()
    };
    let (from, before, was) = (bench.selection(), offset(&mut bench), caret(&mut bench));
    bench.press("pageup");
    assert!(offset(&mut bench) - before > px(400.));
    let away = caret(&mut bench) - was;
    assert!(away.x.abs() < px(8.) && away.y.abs() < px(24.), "{away:?}");
    assert!(bench.selection().end < from.start);
    bench.press("pagedown");
    assert_eq!((offset(&mut bench), bench.selection()), (before, from));
    // At the ends of the note, the caret goes on alone to the first and the last line, in its column.
    for (key, line) in [("pageup", 0), ("pagedown", long.rfind("Line").unwrap())] {
        for _ in 0..60 {
            bench.press(key);
        }
        let now = bench.selection().start;
        assert!((line..line + 24).contains(&now), "{key}: {now} for {line}");
        assert!(in_view(&mut bench));
    }
    // Even an editor that fills its pane can be only two lines high.
    let mut hint = Bench::new("note-view-hint");
    hint.size.set((320., 52.));
    hint.update_and_notify(|_| {});
    let scroll = hint.inspect(|cx| hint.note.scroll(cx));
    hint.shell.expect_words(super::EMPTY_HINT);
    assert_eq!(scroll.max_offset().y, px(0.), "the hint fits in the pane");
    hint.size.set((112., 52.));
    hint.update_and_notify(|_| {});
    assert!(
        scroll.max_offset().y > px(0.),
        "the hint wraps below the edge"
    );
    hint.turn_wheel(scroll.bounds().center(), -200.);
    let shown = hint.text_bounds(|text| text == super::EMPTY_HINT).unwrap();
    assert!(
        shown.bottom() <= scroll.bounds().bottom() + px(1.),
        "{shown:?}"
    );
    hint.click("Next control");
    hint.press("shift-tab");
    hint.type_text("Dawn");
    hint.expect("Dawn‸");
    assert!(in_view(&mut hint));

    // A page that gets lower keeps the whole field in view, with the free room below the caret.
    let mut field = Bench::new("note-view-field");
    field.rows.set(Some(10));
    field.resize(1200., 1080.);
    field.set(&format!("{}‸", "Hold the bridge.\n".repeat(40)));
    field.press("ctrl-end");
    let before = field.expect_unclipped("Note editor").bottom();
    field.resize(1200., 800.);
    assert!(before > px(800.), "the lower page has to scroll");
    field.expect_unclipped("Note editor");
    // Of a field that is higher than the page, the line of the caret stays in view.
    field.rows.set(Some(30));
    field.resize(1200., 1080.);
    field.press("ctrl-end");
    field.resize(1200., 640.);
    let line = field.inspect(|cx| field.note.caret_bounds(cx)).unwrap();
    assert!(
        line.top() >= px(0.) && line.bottom() <= px(640.),
        "{line:?}"
    );
    let mut short = Bench::new("note-pages-short");
    short.set("Ash one.\n\nAsh‸ two.\n\nAsh three.");
    short.press("pagedown");
    short.expect("Ash one.\n\nAsh two.\n\nAsh‸ three.");
    short.press("pageup");
    short.expect("Ash‸ one.\n\nAsh two.\n\nAsh three.");
    // The strip that adds a row to the last table is no place for the caret.
    let table = "Ash one.\n\n| Post | Tree |\n| --- | --- |\n| Gate | Oak |";
    short.set(&format!("‸{table}"));
    short.press("pagedown");
    assert_eq!(short.cell(), Some((1, 0)));
    short.expect(&table.replace("Gate", "‸Gate"));
    // The app's write, words from the file, and an Undo by the app leave what is in view.
    let writes: [fn(&mut NoteBody, &str); 3] = [
        |draft, words| assert!(draft.own_words(words, None)),
        NoteBody::act,
        NoteBody::loaded,
    ];
    let added = "The bell rang.\n\n".repeat(80);
    let column = bench.inspect(|cx| bench.note.scroll(cx).bounds());
    let top = point(column.left() + px(40.), column.top() + px(60.));
    for source in [false, true] {
        for write in writes {
            for (away, whole) in [(px(0.), false), (px(900.), false), (px(900.), true)] {
                bench.set(&mark(&long, far + 2..far + 4));
                let up = gpui::ScrollDelta::Pixels(point(px(0.), away));
                bench.scroll(middle, up, Modifiers::default());
                let line = stop_under(&mut bench, &note, top);
                let before = place(&bench, &note, line).unwrap();
                let words = match whole {
                    false => long.replacen("Line 9 of", &format!("{added}Line 9 of"), 1) + &added,
                    true => "Rewritten. ".repeat(20_000),
                };
                let view = offset(&mut bench);
                write(&mut bench.draft.borrow_mut(), &words);
                bench.update(|_, _, cx| cx.notify());
                if whole {
                    assert_eq!(offset(&mut bench), view, "no line is left");
                    continue;
                }
                let now = place(&bench, &note, line + added.len()).expect("the line is drawn");
                assert_eq!(now, before, "source {source}, away {away}");
                let caret = far + added.len();
                assert_eq!(bench.selection(), caret + 2..caret + 4);
            }
        }
        // A note at its top stays there, and shows the new words.
        bench.set(&mark(&long, 0..0));
        bench.update(|_, _, cx| note.scroll(cx).set_offset(point(px(0.), px(0.))));
        bench.draft.borrow_mut().act(&format!("{added}{long}"));
        bench.update(|_, _, cx| cx.notify());
        assert_eq!(offset(&mut bench), px(0.));
        bench.press("ctrl-e");
        assert_eq!(bench.inspect(|cx| note.is_source(cx)), !source);
    }
    // New lines at the end of a note, formatted and as source.
    for _ in 0..2 {
        bench.set("First‸");
        let mut moves = 0;
        for n in 0..60 {
            let before = offset(&mut bench);
            bench.press("enter");
            bench.insert_text(&format!("Bell {n}"));
            assert!(in_view(&mut bench), "line {n}");
            if offset(&mut bench) != before {
                // The view moves one time for each quarter of the window.
                let free = middle.y * 2. - caret(&mut bench).y;
                assert!(free > middle.y * 0.4, "line {n}: {free:?} below the caret");
                moves += 1;
                if moves == 2 {
                    break;
                }
            }
        }
        assert_eq!(moves, 2);
        // The text keeps its place when the keyboard goes to Find or to another control.
        let end = bench.selection().start;
        let place = bench.at(end);
        bench.press("ctrl-f");
        let find = bench.at(end);
        bench.press("escape");
        let back = bench.at(end);
        bench.click("Next control");
        assert_eq!([find, back, bench.at(end)], [place; 3]);
        // Find can also open and close with the keyboard in the other control.
        let search = bench.inspect(|cx| bench.note.search(cx));
        bench.update(move |_, window, cx| search.open(window, cx));
        let find = bench.at(end);
        bench.press("escape");
        assert!(!bench.focused() && !bench.has_target("Find"));
        assert_eq!([find, bench.at(end)], [place; 2]);
        bench.click_at(place);
        bench.press("ctrl-e");
    }
    // A page's jump: the caret goes there, or the passage shows its mark for a moment.
    bench.load(&long);
    let note = bench.note.clone();
    bench.update(move |_, window, cx| note.jump_to(far, window, cx));
    assert!(in_view(&mut bench) && bench.selection() == (far..far));
    let secret = "Ash.\n\n> [!secret] Key\n> One reed hides it.";
    let table = "One reed.\n\n| Gear | Use |\n| --- | --- |\n| Lantern | A reed pipe |";
    let (first, last) = (table.find("reed").unwrap(), table.rfind("reed").unwrap());
    let secret = (secret, secret.find("reed").unwrap());
    let mut inks = Vec::new();
    let places = [(&*long, far), secret, (table, first), (table, last)];
    // The last one is a passage outside the cell that stays open.
    let places = places.map(|(words, at)| (words, at, true));
    for (words, at, opens) in places.into_iter().chain([(table, first, false)]) {
        let note = bench.note.clone();
        if opens {
            bench.load(words);
            bench.update(move |_, window, cx| note.show_passage(at..at + 4, window, cx));
        } else {
            bench.update(move |_, window, cx| note.mark_passage(at..at + 4, window, cx));
        }
        let at = place(&bench, &bench.note, at).expect("the passage is drawn");
        // The colour over the first letter of the passage, and in the cell beside it.
        let look = |bench: &mut Bench| {
            let shot = bench.shell.screenshot();
            let ink = |at: Point<Pixels>| {
                let (x, y) = (f32::from(at.x) as u32, f32::from(at.y) as u32);
                *shot.get_pixel(x, y)
            };
            let beside = bench.text_bounds(|drawn: &str| drawn == "Lantern");
            assert_eq!(beside.is_some(), words == table);
            let beside = beside.map(|cell| ink(cell.origin + point(px(1.), px(1.))));
            (ink(at + point(px(3.), px(-9.))), beside)
        };
        let marked = look(&mut bench);
        bench.wait(Duration::from_millis(2100));
        let plain = look(&mut bench);
        assert_ne!(marked.0, plain.0, "the mark of {words:?} shows, and goes");
        assert_eq!(marked.1, plain.1, "the cell beside it keeps its colour");
        inks.push(marked.0);
    }
    assert_eq!(inks[3..], [inks[2]; 2], "one mark, in a cell and beside it");
    // A drag held below the column scrolls it, and the selection follows.
    bench.set(&format!("‸{long}"));
    bench.click_word("Line 0 ");
    let from = bench.at(2);
    let below = point(
        from.x,
        bench.expect_bounds("Note editor", "the frame").bottom() + px(30.),
    );
    bench.hold_and_move(from, below);
    let held = bench.selection().end;
    bench.wait(Duration::from_millis(300));
    let now = bench.selection();
    assert!(now.start == 2 && now.end > held && offset(&mut bench) < px(0.));
    bench.release(below);
    let released = offset(&mut bench);
    bench.wait(Duration::from_millis(300));
    assert_eq!(offset(&mut bench), released);
    bench.expect_words(&long);
    // A paragraph taller than the view still has a caret after the wheel scrolls
    // it away. Shift+Up goes to the same wrapped row and column as it did in view.
    let many = "The watch waited.\n".repeat(200);
    let text = format!("{many}{}", "A lantern in the east. ".repeat(12));
    let end = text.len();
    bench.set(&format!("‸{text}"));
    bench.press("ctrl-end");
    assert!(in_view(&mut bench));
    assert_eq!(bench.selection(), end..end);
    bench.press("up");
    let previous = bench.selection().start;
    assert!((many.len() + 1..end).contains(&previous), "a soft wrap");
    bench.press("ctrl-home");
    assert_eq!(bench.selection(), 0..0);
    assert!(in_view(&mut bench));
    bench.press("ctrl-end");
    bench.scroll(middle, up, Modifiers::default());
    assert!(!in_view(&mut bench));
    bench.press("shift-up");
    assert_eq!(bench.selection(), previous..end);
    assert!(in_view(&mut bench));
    bench.press("shift-down");
    assert_eq!(bench.selection(), end..end);
    bench.press("ctrl-home ctrl-f");
    bench.replace_in("Find", "lantern");
    let found = bench.current_match().expect("Find reaches a distant line");
    let frame = bench.inspect(|cx| bench.note.scroll(cx).bounds());
    assert!(frame.contains(&found.center()));
    bench.press("escape");
    bench.expect_words(&text);
}

/// The caret of a new line waits where its first word goes, and that word moves nothing below it.
#[test]
fn a_fresh_line_stands_as_its_words_will() {
    let mut bench = Bench::new("note-fresh-line");
    let mut moved = Vec::new();
    for view in ["Formatted", "Markdown"] {
        for words in [
            "## What happened\n\n## Open threads\n",
            "## What happened\n\nHobb.\n\n## Open threads\n",
            "## What happened\n\nHobb.\n\n\n## Open threads\n",
            "## What happened\n\n\n## Open threads\n",
            "## What happened\n## Open threads\n",
            "## What happened\nHobb.\n## Open threads\n",
            "## Open threads\n\nHobb.\n",
            "## Open threads\n",
            // The empty line is in the note already.
            "## Open threads\n\n",
            "## Open threads\n\n\n",
            "## Open threads\n\nHobb.\n\n",
        ] {
            bench.load(words);
            let next = words.rfind("## Open").filter(|at| *at > 0);
            let line = crate::sessions::fresh_line_at(words, next.unwrap_or(words.len()));
            let note = bench.note.clone();
            bench.update(move |_, window, cx| {
                note.open_line(line, window, cx);
                note.focus(window, cx);
            });
            let places = |bench: &mut Bench| {
                let caret = bench.inspect(|cx| bench.note.drawn_caret(cx));
                let next = bench.text_bounds(|words| words.ends_with("Open threads"));
                [caret, next].map(|drawn| drawn.expect("it is drawn").top())
            };
            let waits = places(&mut bench);
            if view == "Formatted" && words.contains("Hobb.\n\n\n") {
                bench.capture("note-editor__04-fresh-line__1200x800");
            }
            bench.type_text("X");
            let now = places(&mut bench);
            if now != waits {
                moved.push((view, words, waits, now));
            }
        }
        bench.press("ctrl-e");
    }
    assert!(moved.is_empty(), "the first letter moves {moved:#?}");
}

/// Opening a block for writing keeps its look and moves nothing below it.
#[test]
fn a_block_opens_in_place() {
    let opened = |tile: Option<ProseSize>, [at_rest, open]: [&str; 2]| {
        let mut bench = Bench::over(Shell::sized("note-in-place", Seed::World, 1200., 1080.));
        bench.expect_index();
        bench.size.set((640., 960.));
        bench.tile.set(tile);
        bench.load(NOTE);
        let rows = |bench: &mut Bench| {
            let mut rows = bench.texts();
            rows.retain(|(words, _)| {
                ["Later", "The end of the night.", "Wolf"].contains(&words.as_str())
            });
            rows
        };
        let rest = rows(&mut bench);
        assert_eq!(rest.len(), 3);
        let same = |now: Vec<(String, gpui::Bounds<Pixels>)>, open: &str| {
            let rest = rest.iter().filter(|(words, _)| words != open);
            assert_eq!(rest.clone().count(), now.len(), "{open:?}");
            for (was, now) in rest.zip(now) {
                assert_eq!(was.0, now.0, "{open:?}");
                let moved = f32::from((was.1.top() - now.1.top()).abs());
                assert!(moved <= 1., "{open:?} moves {:?} by {moved}", was.0);
            }
        };
        bench.capture(&format!("note-editor__{at_rest}__1200x1080"));
        for word in [
            "Ashford",
            "Tonight",
            "party",
            "Pay",
            "Oats",
            "river",
            "let toll",
            "Two silver",
            "long paragraph",
        ] {
            bench.click_word(word);
            let shown = bench.inspect(|cx| bench.note.input(cx).read(cx).value().to_string());
            assert!(
                !shown.starts_with(['#', '-', '>']),
                "{word}: no marks in {shown:?}"
            );
            same(rows(&mut bench), word);
            bench.expect_words(NOTE);
        }
        for (at, _) in NOTE.match_indices("\n\n") {
            bench.select(at + 1..at + 1, false);
            same(rows(&mut bench), &NOTE[..at + 1]);
        }
        let later = NOTE.find("Later").unwrap();
        bench.select(later..later, false);
        let (was, now) = (rest[1].1, bench.at(later));
        assert!(rest[1].0 == "Later" && (was.left() - now.x).abs() <= px(1.));
        bench.capture(&format!("note-editor__{open}__1200x1080"));
        bench
    };
    drop(opened(
        Some(ProseSize::Large),
        ["17-large-at-rest", "18-large-open"],
    ));
    let mut bench = opened(None, ["01-at-rest", "02-open"]);
    bench.press("ctrl-e");
    bench.capture("note-editor__03-source__1200x1080");
    bench.screen_reader();
    let tree = bench.accessibility_tree().to_string();
    assert!(
        tree.contains("Note editor"),
        "the text area has the note's name"
    );
    // The lines break at the same words, in a pane that is wider than the words and in a narrow one.
    let run = "oak elm fir ash ".repeat(10);
    let words = format!(
        "{run}plain\n\n- [ ] {run}task\n  1. {run}nested\n     - {run}deep\n\n> {run}quoted\n>\n> - {run}listed\n\n> [!warning] Ice\n> {run}warned\n\n```\n{run}typed\n```\n\n## Road\n\nEnd."
    );
    let more = format!("- Ash\n\n  {run}\n  below\n\n> - Elm\n>\n>   {run}also\n\nEnd.");
    // A word on a later row of an indented line.
    let indented =
        format!("- Ash\n\n  {run}reed {run}\n\n  ```\n  {run}typha {run}\n  ```\n\nEnd.");
    let cases = [
        "plain", "task", "nested", "deep", "quoted", "listed", "warned", "typed",
    ]
    .map(|word| (&words, word))
    .into_iter()
    .chain(["below", "also"].map(|word| (&more, word)))
    .chain(["reed", "typha"].map(|word| (&indented, word)));
    for view in ["Formatted", "Source"] {
        bench.press("ctrl-e");
        for (width, tile) in [(1100., None), (480., None), (1100., Some(ProseSize::Large))] {
            bench.size.set((width, 1060.));
            bench.tile.set(tile);
            for (words, word) in cases.clone() {
                bench.load(words);
                let (at, end) = (bench.of(word) + 1, bench.of("End."));
                bench.select(end..end, false);
                let was = (bench.at(at), bench.at(end));
                bench.select(at..at, false);
                if (view, width, tile, word) == ("Formatted", 1100., None, "task") {
                    bench.capture("note-editor__14-wide-item__1200x1080");
                }
                let now = (bench.at(at), bench.at(end));
                let moved = [now.0 - was.0, now.1 - was.1];
                let stays = |by: &Point<Pixels>| by.x.abs() <= px(1.) && by.y.abs() <= px(1.);
                assert!(
                    moved.iter().all(stays),
                    "{word} moves, {view} at {width}, {tile:?}: {moved:?}"
                );
            }
        }
    }
    bench.press("ctrl-e");
    bench.tile.set(None);
    // Blocks that a selection opens together take the height that they have, new words too.
    for marked in [
        "## Road\n‸\nElm grove\n\nEnd.",
        "### R‸oad\n\nElm grove\n\nEnd.",
        "## R‸oad\nElm grove\n\nEnd.",
        "A‸sh\n\n# Road\n\n| A | B |\n| - | - |\n| C | D |\n\nElm grove\n\nEnd.",
    ] {
        bench.set(marked);
        let (grove, end) = (bench.of("grove"), bench.of("End."));
        let (from, to, row) = (bench.selection().start, bench.at(grove), bench.at(end));
        bench.click_at_with(to, Modifiers::shift());
        assert_eq!(bench.selection(), from..grove);
        let opened = bench.at(end);
        bench.press("delete");
        bench.press("ctrl-z");
        assert_eq!(bench.selection(), from..grove);
        for now in [opened, bench.at(end)] {
            assert!((now.y - row.y).abs() <= px(1.), "{marked:?} moves the end");
        }
    }
}

#[test]
fn tab_reaches_the_links_and_leaves_the_note() {
    let mut bench = Bench::new("note-tab");
    let focused = || kit::probe::unique_name(|name| name.starts_with(FOCUSED));
    let lines = "Quiet water.\n\n".repeat(150);
    let words = format!(
        "[Before](https://example.com/b)\n\n{lines}Here.\n\n{lines}## First\n\n[Inside](https://example.com/i)\n\n## Next\n\n[After](https://example.com/a)\n"
    );
    let here = words.find("Here").unwrap();
    bench.set(&mark(&words, here..here));
    bench.press("shift-tab");
    assert_eq!(
        focused(),
        Some(format!("{FOCUSED}Before")),
        "a link far above"
    );
    bench.select(here..here, false);
    for (keys, stop) in [
        ("tab", "Section: First"),
        ("enter tab", "Section: Next"),
        ("shift-tab", "Section: First"),
        ("space tab", "Inside"),
    ] {
        bench.press(keys);
        assert_eq!(focused(), Some(format!("{FOCUSED}{stop}")), "after {keys}");
    }
    // Escape, then Tab, leaves a list; another key between them takes that back.
    bench.set("- ash\n- b‸irch");
    bench.press("escape tab");
    bench.expect_words("- ash\n- birch");
    assert!(!bench.focused());
    bench.set("- ash\n- b‸irch");
    bench.press("escape left tab");
    bench.expect("- ash\n  - ‸birch");
}

#[test]
fn sections_fold() {
    let mut bench = Bench::new("note-folds");
    let words =
        "Lead.\n\n## First\n\nOne lantern.\n\n### Child\n\nTwo oars.\n\n## Next\n\nThree bells.";
    bench.set(&mark(words, 0..0));
    bench.click("Section: First");
    assert!(
        !bench.painted("One lantern") && !bench.painted("Two oars") && bench.painted("Three bells")
    );
    bench.click("Section: First");
    assert!(bench.painted("Two oars"));
    // The keys fold the section around the caret, and the section around that one.
    let two = words.find("Two").unwrap();
    bench.select(two..two, false);
    bench.press("ctrl-shift-[");
    assert!(!bench.painted("Two oars") && bench.painted("One lantern"));
    bench.click_word("One");
    bench.press("ctrl-shift-[");
    assert!(!bench.painted("One lantern"));
    bench.press("ctrl-shift-]");
    assert!(bench.painted("One lantern"));
    // The arrows step over a fold, a caret put in it opens it, and Source keeps the rest.
    bench.click("Section: Next");
    let note = bench.note.clone();
    bench.update(move |_, window, cx| note.jump_to(two, window, cx));
    assert!(place(&bench, &bench.note, two).is_some() && !bench.painted("Three bells"));
    // The arrow stays while the DM writes the heading in Source.
    bench.press("ctrl-e");
    bench.click_word("First");
    bench.capture("note-editor__15-source-heading__1200x800");
    assert!(
        bench.has_target("Section: First"),
        "an open heading in Source keeps its arrow"
    );
    bench.press("ctrl-e");
    assert!(!bench.painted("Three bells"));
    // A find opens the fold that holds the words.
    bench.press("ctrl-f");
    bench.type_text("bells");
    assert!(bench.painted("Three bells") && bench.shows_text("1 of 1"));
    bench.press("escape");
    assert!(bench.focused());
    bench.expect_words(words);
    // A copy has the words of a closed section. No act takes them away before they show.
    let end = words.find("bells").unwrap();
    let drawn = |words: &str| Some(words.replace('#', "").replace("\n ", "\n"));
    for act in ["ctrl-v", "ctrl-x", "delete", "backspace", "enter", "x"] {
        let press = |bench: &mut Bench| match act {
            "x" => bench.type_text(act),
            _ => bench.press(act),
        };
        bench.load(words);
        bench.select(0..0, false);
        bench.click("Section: First");
        let (from, to) = (bench.at(1), bench.at(end));
        bench.drag(from, to);
        bench.press("ctrl-c");
        assert_eq!(bench.clipboard_text(), drawn(&words[1..end]));
        assert!(!bench.painted("One lantern"), "the page stays as it is");
        press(&mut bench);
        assert_eq!((bench.words(), bench.selection()), (words.into(), 1..end));
        assert!(bench.painted("One lantern") && bench.painted("Two oars"));
        press(&mut bench);
        let now = bench.words();
        assert_eq!(now.contains("One lantern"), act == "ctrl-v", "{act}: {now}");
    }
    bench.load(words);
    bench.select(0..0, false);
    bench.click("Section: First");
    let (from, to) = (bench.at(0), bench.at(end));
    bench.drag(from, to);
    bench.press("ctrl-a ctrl-c");
    assert_eq!(bench.clipboard_text(), drawn(words));
}

/// The blocks that the text area shows as Markdown stay as the page draws them.
#[test]
fn a_selection_opens_no_callout_and_no_code() {
    let mut bench = Bench::new("note-selection-drawn");
    let words = "First words.\n\n> [!warning] Ice\n> The ice is thin.\n\nLast words.";
    bench.load(words);
    for (from, to) in [("First", "thin"), ("Last", "thin")] {
        let [from, to] = [from, to].map(|words| bench.of(words));
        let [from, to] = [from, to].map(|at| bench.at(at));
        bench.drag(from, to);
        assert!(bench.painted("Ice") && !bench.painted("[!warning]"));
    }
    bench.capture("note-editor__22-selection-callout__1200x800");
    let code = "```\nAsh\n```\n```\nElm\n```";
    for keys in ["ctrl-c", "backspace", "ctrl-x"] {
        bench.load(code);
        bench.select(0..0, false);
        bench.press("ctrl-a");
        assert!(bench.painted("Ash") && bench.painted("Elm") && !bench.painted("```"));
        assert!(bench.focused());
        bench.press("ctrl-c");
        assert_eq!(bench.clipboard_text().as_deref(), Some(code));
        bench.press(keys);
        bench.type_text("x");
        bench.type_text("y");
        bench.expect_words("xy");
    }
    // Words of several blocks are no phrase for Find.
    bench.set("«Ash\n\nElm»");
    bench.press("ctrl-f");
    assert!(!bench.shows_text("1 of 1"));
}

/// The end of a selection can go into words that the page does not draw. They show before an act
/// takes them.
#[test]
fn no_act_takes_the_words_of_a_closed_callout_unseen() {
    let mut bench = Bench::new("note-selection-callout");
    // The page keeps a callout open by its title.
    for (act, title) in [("Q", "Clue"), ("ctrl-x", "Debt"), ("delete", "Gold")] {
        let press = |bench: &mut Bench| match act {
            "Q" => bench.type_text(act),
            _ => bench.press(act),
        };
        let words = format!("> [!secret]- {title}\n> The duke pays 50 crowns.\n\nLast.");
        bench.load(&words);
        let [from, to] = [bench.of("ast."), bench.of(title) + 2].map(|at| bench.at(at));
        bench.drag(from, to);
        bench.press("shift-down");
        let selected = bench.selection();
        assert!(!bench.painted("50 crowns"));
        press(&mut bench);
        assert_eq!(
            (bench.words(), bench.selection()),
            (words.clone(), selected)
        );
        assert!(bench.painted("50 crowns"), "{act}");
        press(&mut bench);
        assert!(!bench.words().contains("50 crowns"), "{act}");
        bench.press("ctrl-z");
        bench.expect_words(&words);
    }
    // They show while an input method composes the words that go in their place.
    let words = "> [!secret]- Pact\n> The duke pays 50 crowns.\n\nLast.";
    bench.load(words);
    let [from, to] = [bench.of("ast."), bench.of("Pact") + 2].map(|at| bench.at(at));
    bench.drag(from, to);
    bench.press("shift-down");
    bench.compose("ふ");
    assert!(bench.painted("50 crowns"));
    // A phrase that ends without words puts the old ones back.
    bench.compose("");
    bench.expect_words(words);
    bench.compose("ふ");
    bench.commit("舟");
    assert!(bench.words().contains('舟') && !bench.words().contains("50 crowns"));
    bench.press("ctrl-z");
    bench.expect_words(words);
    // A callout with only a title hides nothing.
    bench.load("> [!secret]- Empty\n\nLast.");
    bench.press("ctrl-a delete");
    bench.expect_words("");
}

/// A view of one section, and a block that Splat writes, leave the words around them.
#[test]
fn a_part_of_a_note_keeps_the_rest() {
    use splat_note_editor::PartRule;
    let section = |words: &str| {
        let start = words
            .find("## Open\n")
            .map_or(0, |at| at + "## Open\n".len());
        let rest = &words[start..];
        start..start + rest.find("## Loot").unwrap_or(rest.len())
    };
    let shell = Shell::new("note-part", Seed::Empty);
    let mut bench = Bench::with(shell, move |window, cx| {
        NoteHandle::part(PartRule::Bounded(Rc::new(section)), window, cx)
    });
    let words = "## Plan\n\nMeet the ferry.\n\n## Open\n\nAsk Rowan.\n\n## Loot\n\nOne oar.";
    bench.load(words);
    assert!(bench.painted("Ask Rowan"));
    assert!(!bench.painted("Meet the ferry") && !bench.painted("One oar"));
    bench.click_word("Ask");
    bench.press("ctrl-end");
    bench.type_text("Now.");
    let typed = bench.words();
    assert!(
        typed.contains("Now.") && typed.find("Now.") < typed.find("## Loot"),
        "{typed}"
    );
    bench.press("ctrl-z");
    bench.expect_words(words);
    // The line under a table that ends the part is in the part.
    let table = "## Open\n\n| Post |\n| --- |\n| East |";
    bench.load(&format!("{table}\n## Loot"));
    bench.select(0..0, false);
    let east = bench.cell_at("East");
    bench.click_at(east);
    bench.press("enter enter");
    bench.type_text("Gold.");
    bench.expect_words(&format!("{table}\n\nGold.\n\n## Loot"));
    let gold = bench.of("Gold.");
    assert!(place(&bench, &bench.note, gold).is_some() && !bench.painted("Loot"));
    // A block that Splat writes is one line with its name; the keys go over it.
    let mut bench = Bench::new("note-managed");
    let data = "Lead.\n\n> [!note]- Splat data\n> hp: 3\n\nLast.";
    bench.set(&format!("‸{data}"));
    assert!(bench.painted("Splat data") && !bench.painted("hp: 3"));
    bench.capture("note-editor__11-managed__1200x800");
    bench.press("ctrl-end");
    bench.type_text("Q");
    bench.expect_words(&format!("{data}Q"));
}

#[test]
fn find_and_replace_in_the_note() {
    let mut bench = Bench::new("note-find");
    // Code in the open paragraph has the mark too.
    bench.set("Pay the `ferry toll gate` now‸.");
    bench.press("ctrl-f");
    bench.type_text("ferry toll");
    let picture = bench.screenshot();
    let scale = picture.width() as f32 / f32::from(bench.size().width);
    let [marked, code] = ["ferry", "toll"].map(|word| {
        let blank = bench.of(word) + word.len();
        let at = bench.at(blank).map(|side| (f32::from(side) * scale) as u32);
        *picture.get_pixel(at.x, at.y)
    });
    assert_ne!(marked, code);
    bench.press("escape");
    // A link keeps its own ink. The mark stays distinct in the raw Markdown too.
    bench.set("‸Map.\n\nCross [the ferry](https://example.com).");
    for view in ["link", "source"] {
        bench.press("ctrl-f");
        bench.replace_in("Find", "ferry");
        let picture = bench.capture_pixels(&format!("note-editor__04-find-{view}__1200x800"));
        let mark = bench.current_match().expect("the marked word");
        let c = crate::gui::theme::colors();
        assert!(
            bench.has_ink(
                &picture,
                point(mark.center().x, mark.top()),
                c.result.warning
            ),
            "{view} has a clear top edge"
        );
        assert!(
            bench.paints(&picture, mark, c.found),
            "the {view} mark keeps its dark ground"
        );
        if view == "link" {
            assert!(
                bench.paints(&picture, mark, c.accent),
                "the link keeps its colour"
            );
        }
        bench.press("escape ctrl-e");
    }
    // A selection in the Find field, then in a Markdown address under the current match.
    bench
        .set("‸See [the ford](https://example.com/ford) and [the gate](https://example.com/gate).");
    bench.press("ctrl-e ctrl-f");
    bench.replace_in("Find", "example.com");
    bench.press("ctrl-a");
    let c = crate::gui::theme::colors();
    let picture = bench.capture_pixels("note-editor__04-find-field-selected__1200x800");
    let field = bench.expect_unclipped("Find");
    assert!(bench.paints(&picture, field, c.well.blend(c.selection)));
    assert!(
        bench.paints(&picture, field, c.accent_fill),
        "the field marks the end opposite the caret"
    );
    let (start, end) = (bench.of("https"), bench.of(") and"));
    bench.select(start..end, false);
    let picture = bench.capture_pixels("note-editor__04-find-address-selected__1200x800");
    let mark = bench.current_match().expect("the first address");
    assert!(bench.paints(&picture, mark, c.found.blend(c.selection)));
    assert!(
        bench.paints(&picture, mark, c.faint),
        "the address keeps its ink"
    );
    assert!(bench.has_ink(
        &picture,
        point(mark.center().x, mark.top()),
        c.result.warning.blend(c.selection),
    ));
    bench.press("escape ctrl-e");
    // The match that Find has is the one that Replace takes. No match is no change.
    let [same, second, all] = [
        "The ferry waits. The **ferry** sinks.\n\n- One ferry",
        "The ferry waits. The **barge** sinks.\n\n- One ferry",
        "The barge waits. The **barge** sinks.\n\n- One barge",
    ];
    // A match over a mark is skipped. Its place is the start of its row, before the first cell.
    let [row, first] = ["gate watch", "barge"]
        .map(|cell| format!("Road.\n\n| A | B |\n|---|---|\n| {cell} | **gate** watch |"));
    let (row, first) = (&*row, &*first);
    let web = "A ghost\u{2011}lit road.";
    let both = "A ghost\u{2011}lit road, a ghost-lit gate.";
    let skipped = "Replaced 0. Skipped 1. Edit in Markdown.";
    let rest = "Replaced 1. Skipped 1. Edit in Markdown.";
    for (same, words, act, count, said, after) in [
        (same, "ferry", "Replace", "2 of 3", "Replaced 1.", second),
        (same, "ferry", "Replace all", "2 of 3", "Replaced 3.", all),
        (row, "gate watch", "Replace", "2 of 2", skipped, row),
        (row, "gate watch", "Replace all", "2 of 2", rest, first),
        (same, "zebra", "Replace", "No matches", "No matches", same),
        (
            same,
            "zebra",
            "Replace all",
            "No matches",
            "No matches",
            same,
        ),
        (
            web,
            "ghost-lit",
            "Replace",
            "1 of 1",
            "Replaced 1.",
            "A barge road.",
        ),
        (
            both,
            "ghost-lit",
            "Replace all",
            "2 of 2",
            "Replaced 2.",
            "A barge road, a barge gate.",
        ),
    ] {
        bench.set(&format!("‸{same}"));
        bench.press("ctrl-f");
        bench.type_text(words);
        bench.press("enter");
        for keys in ["", "ctrl-h"] {
            bench.press(keys);
            assert!(bench.shows_text(count), "{words}, {keys}: {count}");
        }
        bench.replace_in("Replace with", "barge");
        bench.click(act);
        assert!(bench.shows_text(said), "{words}, {act}: {said}");
        // The skipped match was the last one: one more press changes nothing.
        if said == skipped {
            bench.click(act);
        }
        bench.press("escape");
        bench.expect_words(after);
    }
    bench.set("‸The ferry waits. The **ferry** sinks.\n\n- One ferry");
    bench.press("ctrl-h");
    bench.type_text("ferry");
    assert!(bench.shows_text("1 of 3"));
    bench.press("enter");
    assert!(bench.shows_text("2 of 3"));
    let picture = bench.capture_pixels("note-editor__04-find__1200x800");
    let mark = bench.current_match().expect("the second ferry");
    let edge = crate::gui::theme::colors().result.warning;
    assert!(
        bench.has_ink(&picture, point(mark.center().x, mark.top()), edge),
        "the current match has a clear top edge"
    );
    bench.replace_in("Replace with", "barge");
    bench.click("Replace");
    bench.expect_words("The ferry waits. The **barge** sinks.\n\n- One ferry");
    bench.click("Replace all");
    bench.expect_words("The barge waits. The **barge** sinks.\n\n- One barge");
    let note = bench.note.clone();
    bench.update(move |_, window, cx| note.focus(window, cx));
    bench.press("ctrl-z");
    bench.expect_words("The ferry waits. The **barge** sinks.\n\n- One ferry");
    // Each mark shows on each ground: code in a line, a box, a code block and a rolled row.
    let boxes = "By `reed 9` here.\n\n> [!read-aloud] Dusk\n> A reed bends low.\n\n> [!secret] Key\n> One reed hides it.\n\n> [!warning] Ice\n> No reed holds you.\n\n```\nroll reed 3\n```\n\n<!-- splat:rolls key=gift dice=1d6 -->\n\n| d6 | Gift |\n| --- | --- |\n| 1-6 | A reed pipe |\n\nThe end.";
    bench.set(&format!("{boxes}‸"));
    bench.click("Roll 1d6");
    bench.select(boxes.len()..boxes.len(), false);
    let top = |bench: &mut Bench| {
        let note = bench.note.clone();
        bench.update(move |_, _, cx| note.scroll(cx).set_offset(Point::default()));
    };
    top(&mut bench);
    let reeds: Vec<_> = boxes.match_indices("reed").map(|(at, _)| at).collect();
    // The colour over the first letter of each `reed`.
    let inks = |bench: &mut Bench, picture: &image::RgbaImage| {
        let scale = picture.width() as f32 / 1200.;
        let ink = |at: &usize| {
            let note = bench.note.clone();
            // A rolled row has no place for each word.
            let at = if Some(at) == reeds.last() {
                let cell = bench.text_bounds(|drawn: &str| drawn == "A reed pipe");
                cell.map(|cell| cell.origin)
            } else {
                place(bench, &note, *at).map(|at| at + point(px(1.), px(-9.)))
            };
            let at = at.expect("each word is drawn");
            *picture.get_pixel(
                (f32::from(at.x) * scale) as u32,
                (f32::from(at.y) * scale) as u32,
            )
        };
        reeds.iter().map(ink).collect::<Vec<_>>()
    };
    let picture = bench.screenshot();
    let plain = inks(&mut bench, &picture);
    // The three kinds have one ground, with air above the first line and below the last.
    for [first, last] in [
        ["Dusk", "A reed bends"],
        ["Key", "One reed"],
        ["Ice", "No reed"],
    ] {
        let [first, last] = [first, last].map(|words| {
            let at = bench.text_bounds(|drawn: &str| drawn.contains(words));
            at.unwrap_or_else(|| panic!("{words} is drawn"))
        });
        for y in [first.top() - px(2.), last.bottom() + px(2.)] {
            let ground = crate::gui::theme::colors().raised;
            assert!(
                bench.has_ink(&picture, point(first.left(), y), ground),
                "{first:?}"
            );
        }
    }
    let mut covered = Vec::new();
    for mark in ["passage", "match", "selection"] {
        match mark {
            "passage" => {
                let note = bench.note.clone();
                bench.update(move |_, window, cx| note.mark_passage(0..boxes.len(), window, cx));
            }
            "match" => {
                bench.press("ctrl-f");
                bench.type_text("reed");
            }
            _ => {
                bench.press("escape");
                top(&mut bench);
                let (from, to) = (bench.of("By"), bench.of("The end"));
                let (from, to) = (bench.at(from), bench.at(to));
                bench.hold_and_move(from, to);
            }
        }
        let picture = bench.capture_pixels(&format!("note-editor__19-{mark}-on-grounds__1200x800"));
        if mark != "match" {
            let at = bench.at(boxes.find("\n\n").unwrap() + 1);
            let c = crate::gui::theme::colors();
            if mark == "passage" {
                assert!(
                    bench.has_ink(&picture, at, c.page),
                    "the empty line needs no mark of its own at {at:?}"
                );
            } else {
                assert!(
                    bench.has_ink(&picture, at, c.page.blend(c.selection)),
                    "a selected line break needs a visible cell at {at:?}"
                );
            }
        }
        let shown = inks(&mut bench, &picture).into_iter().zip(&plain);
        let under = reeds
            .iter()
            .zip(shown)
            .filter(|(_, (now, plain))| now == *plain);
        covered.extend(under.map(|(at, _)| (mark, boxes[*at..].lines().next())));
        // The mark of the passage goes, so that it cannot stand for the next one.
        bench.wait(Duration::from_millis(2100));
    }
    assert_eq!(covered, [], "a ground covers these marks");
    let end = bench.of("The end");
    let end = bench.at(end);
    bench.release(end);
    // Escape closes the bar on the match: the next letter goes in there, and Undo takes it back. A
    // match over a hidden mark is selected with the mark.
    let row = "| Post | Bell |\n| --- | --- |\n| Gate |";
    for (words, find, after, typed) in [
        (
            "‸Elm.\n\nThe ferry.",
            "ferry",
            "Elm.\n\nThe «ferry».",
            "Elm.\n\nThe Q.",
        ),
        (
            &*format!("Elm‸\n\n{row} **Old** oak |"),
            "oak",
            &*format!("Elm\n\n{row} **Old** «oak» |"),
            &*format!("Elm\n\n{row} **Old** Q |"),
        ),
        (
            &*format!("«Elm»\n\n{row} **Old** oak |"),
            "old oak",
            &*format!("Elm\n\n{row} **«Old** oak» |"),
            &*format!("Elm\n\n{row} Q |"),
        ),
        (
            "«Elm»\n\nBy the **old** oak.",
            "old oak",
            "Elm\n\nBy the **«old** oak».",
            "Elm\n\nBy the Q.",
        ),
        (
            "«Elm»\n\nBy the old<!-- 7 --> oak.",
            "old oak",
            "Elm\n\nBy the «old<!-- 7 --> oak».",
            "Elm\n\nBy the <!-- 7 -->Q.",
        ),
        ("Elm‸ and oak", "ash", "Elm‸ and oak", "ElmQ and oak"),
        ("Elm‸ and oak", "", "Elm‸ and oak", "ElmQ and oak"),
    ] {
        for close in ["escape", "ctrl-enter"] {
            bench.set(words);
            bench.press("ctrl-f");
            bench.replace_in("Find", find);
            bench.press(close);
            if after.contains('«') || close == "escape" {
                bench.expect(after);
                assert!(bench.focused(), "{close} from {find:?}");
                bench.type_text("Q");
                bench.expect_words(typed);
                bench.press("ctrl-z");
                bench.expect_words(&words.replace(['«', '»', '‸'], ""));
            } else {
                bench.press("escape");
            }
        }
    }
}

/// Where `gate watch` shows, as this test reads the raw note: its first letter, or the start of the link
/// that shows it, and whether Replace takes it.
fn gates(note: &str) -> Vec<(usize, bool)> {
    let gates = note.match_indices("gate").map(|(at, _)| at);
    let whole = gates.filter_map(|at| {
        let (before, rest) = (&note[..at], &note[at + 4..]);
        let link = before
            .rfind("[[")
            .filter(|link| !before[*link..].contains("]]"));
        let taken = rest.starts_with(" watch");
        (taken || rest.starts_with("** watch"))
            .then(|| (link.unwrap_or(at), taken && link.is_none()))
    });
    whole.collect()
}

fn gate_table(rows: &str) -> String {
    format!("Road.\n\n| A | B |\n|---|---|\n{rows}")
}

/// Each kind of words with each kind of new words. The match after Replace is the first one from the
/// end of the new words. After a skip, it is the next one.
#[test]
fn replace_goes_to_the_first_match_after_its_words() {
    const SESSION: &str = "[[Session 1 - gate watch]]";
    let mut shell = Shell::new("note-replace", Seed::Campaign);
    for title in ["gate watch", "Gatehouse at the East Gate"] {
        crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, title);
    }
    let mut bench = Bench::over(shell);
    // Whole word takes the first of two matches out of a label. The mark stays on the other one.
    bench.load("[[Session 2 - Gatehouse at the East Gate]]\n\nSouth gate.");
    let find = bench.note.clone();
    bench.update(move |_, window, cx| find.search(cx).open(window, cx));
    bench.type_text("gate");
    bench.press("enter");
    let label = |bench: &mut Bench| {
        let note = bench.note.clone();
        bench.inspect(move |cx| note.search(cx).current_source()) == Some(0)
    };
    assert!(bench.current() == Some(1) && label(&mut bench));
    bench.click_through(&["Find options", "Whole word"]);
    assert!(bench.shows_text("1 of 2") && label(&mut bench));
    bench.press("escape");
    let last = "| gate watch | x |";
    let kinds = [
        (
            "a paragraph",
            "The gate watch watch, a gate watch and a gate watch.".to_owned(),
        ),
        (
            "two paragraphs",
            "Road.\n\nThe gate watch watch.\n\nA gate watch.".to_owned(),
        ),
        (
            "a link that shows a name",
            format!("Road.\n\nThe gate watch watch.\n\nSee {SESSION}.\n\nA gate watch."),
        ),
        (
            "two cells",
            gate_table(&format!("| gate watch watch | gate watch |\n{last}")),
        ),
        (
            "a cell with a mark",
            gate_table(&format!("| gate watch watch | **gate** watch |\n{last}")),
        ),
        (
            "a cell with a link that shows a name",
            gate_table(&format!("| gate watch watch | {SESSION} |\n{last}")),
        ),
        (
            "a list",
            "Road.\n\n- gate watch watch\n- The gate watch".to_owned(),
        ),
    ];
    // A note at rest draws the new words. With a caret, it shows their source.
    let kinds = [true, false].map(|rest| kinds.iter().map(move |kind| (rest, kind)));
    for (rest, (kind, note)) in kinds.into_iter().flatten() {
        for with in [
            "barge",
            "",
            "gate watch tower",
            "**gate** watch",
            SESSION,
            // It joins with the next word to a new match.
            "the gate",
            // A cell does not take a bar.
            "a|b",
        ] {
            let case = format!("{kind}, {with:?}, at rest: {rest}");
            let mut note = note.clone();
            bench.load(&note);
            if !rest {
                bench.select(0..0, false);
            }
            let named = bench.has_text(|text| text.contains("Session 1: gate watch"));
            assert_eq!(named, note.contains(SESSION), "{case}");
            let handle = bench.note.clone();
            bench.update(move |_, window, cx| handle.search(cx).open(window, cx));
            bench.type_text("gate watch");
            bench.press("ctrl-h");
            bench.replace_in("Replace with", with);
            let (mut next, mut presses) = (0, 0);
            loop {
                let found = gates(&note);
                let current = found.iter().position(|(at, _)| *at >= next);
                assert_eq!(bench.current(), current, "{case}, after {presses} presses");
                if let Some(at) = current {
                    // A step back and forth shows the count again.
                    bench.click("Previous match");
                    bench.click("Next match");
                    let count = format!("{} of {}", at + 1, found.len());
                    assert!(bench.shows_text(&count), "{case}: {count}");
                }
                bench.click("Replace");
                let Some(at) = current else { break };
                let (at, taken) = found[at];
                presses += 1;
                if taken && !(with.contains('|') && note.contains("---")) {
                    note.replace_range(at..at + "gate watch".len(), with);
                    next = at + with.len();
                } else {
                    next = at + 1;
                }
                assert_eq!(bench.words(), note, "{case}, press {presses}");
            }
            assert_eq!(bench.words(), note, "{case}: no match is left");
            assert_eq!(bench.current(), None, "{case}: only the DM starts over");
            assert!(presses >= 2, "{case}: {presses}");
            let handle = bench.note.clone();
            assert_eq!(bench.inspect(move |cx| handle.at_rest(cx)), rest, "{case}");
            bench.press("escape");
        }
    }
}

/// An edit elsewhere in the note. While there are as many matches, the current one keeps its number.
/// Else it is the first one from its old place.
#[test]
fn an_edit_keeps_the_current_match() {
    let mut bench = Bench::new("note-find-edit");
    for (kind, note) in [
        (
            "a paragraph",
            "East gate watch.\n\nThe gate watch and the gate watch.".to_owned(),
        ),
        (
            "a cell",
            gate_table("| East | gate watch |\n| x | **gate** watch |\n| West | gate watch |"),
        ),
    ] {
        for (edit, place, typed) in [
            ("a letter less", "East", ""),
            ("a letter more", "East", "s"),
            ("a match more", "East", " gate watch"),
            ("a match less", "gate", ""),
        ] {
            bench.set(&format!("‸{note}"));
            bench.press("ctrl-f");
            bench.type_text("gate watch");
            bench.press("enter");
            let in_cell = note.contains("---");
            if in_cell {
                let cell = bench.cell_at("East");
                bench.click_at(cell);
            }
            let caret = note.find(place).unwrap() + place.len();
            bench.select(caret..caret, false);
            assert_eq!(bench.cell().is_some(), in_cell, "{kind}, {edit}");
            let (mut was, mut current) = (gates(&note), 1);
            assert_eq!(bench.current(), Some(current), "{kind}, {edit}");
            let letters = typed.chars().map(String::from);
            let less = typed.is_empty().then(|| "backspace".to_owned());
            let edited = match typed {
                "" => format!("{}{}", &note[..caret - 1], &note[caret..]),
                _ => format!("{}{typed}{}", &note[..caret], &note[caret..]),
            };
            for key in letters.chain(less).chain(["ctrl-z".to_owned()]) {
                if key == "ctrl-z" {
                    assert_eq!(bench.words(), edited, "{kind}, {edit}: each letter is in");
                }
                match key.len() {
                    1 => bench.type_text(&key),
                    _ => bench.press(&key),
                }
                let now = gates(&bench.words());
                if now.len() != was.len() {
                    let first = now.iter().position(|(at, _)| *at >= was[current].0);
                    current = first.expect("a match after the old place");
                }
                let case = format!("{kind}, {edit}, {key}: {:?}", bench.words());
                assert_eq!(bench.current(), Some(current), "{case}");
                was = now;
            }
            assert_eq!(bench.words(), note, "{kind}, {edit}: Undo");
            bench.press("escape");
        }
    }
}

/// A campaign with two notes of one name, a note with a heading, and a book's creature.
fn linked(name: &str, width: f32, height: f32) -> Bench {
    let mut shell = Shell::sized(name, Seed::World, width, height);
    let root = shell.campaign().path;
    for (path, words) in [
        ("Folk/Bran.md", "# Bran\n\nThe smith.\n"),
        ("Places/Bran.md", "# Bran\n\nA village.\n"),
        ("Places/Dust.md", "# Dust\n\n## Road\n\nDry. ^dry\n"),
        ("Places/Dust Hollow.md", "# Dust Hollow\n"),
        ("Canvases/Low water.canvas", "{}"),
    ] {
        splat_campaign::file_batch::outside::create(root.join(path), words).unwrap();
    }
    shell.reload_index(None);
    Bench::over(shell)
}

#[test]
fn the_link_picker() {
    let mut bench = linked("note-links", 1200., 800.);
    // The note, the words typed, the keys, the note after them. One Ctrl+Z takes the link back.
    for (before, typed, keys, after) in [
        ("Met ‸", "[[cinder wolf", "enter", "Met [[Cinder Wolf]]‸"),
        ("Met ‸", "[[dust", "enter", "Met [[Dust]]‸"),
        ("Met ‸", "[[bran", "enter", "Met [[Folk/Bran|Bran]]‸"),
        (
            "Met ‸",
            "[[low wa",
            "enter",
            "Met [[Low water.canvas|Low water]]‸",
        ),
        (
            "| A |\n|---|\n| ‸ |",
            "[[low water.canvas|the map",
            "enter",
            "| A |\n|---|\n| [[Low water.canvas\\|the map]]‸ |",
        ),
        // The first row is active before a letter is typed: the link nearest before the caret.
        (
            "By [[Dust]] and [[Verori]] ‸, not [[Dust Hollow]]",
            "[[",
            "enter",
            "By [[Dust]] and [[Verori]] [[Verori]]‸, not [[Dust Hollow]]",
        ),
        (
            "Met ‸",
            "[[dust#road|the trail",
            "enter",
            "Met [[Dust#Road|the trail]]‸",
        ),
        ("Met ‸", "[[dust", "escape", "Met [[dust‸"),
        ("Met ‸", "[[dust", "tab", "Met [[dust‸"),
        ("Met ‸", "[[dust", "home", "‸Met [[dust"),
        ("‸Bran owes rent", "[[", "end", "[[Bran owes rent‸"),
        (
            "| A |\n|---|\n| ‸ |",
            "[[cinder wolf|wolf",
            "enter",
            "| A |\n|---|\n| [[Cinder Wolf\\|wolf]]‸ |",
        ),
        (
            "## Lantern ford\n\nBring a lamp. ^mark-1\n\n‸",
            "[[#lan|there",
            "enter",
            "## Lantern ford\n\nBring a lamp. ^mark-1\n\n[[#Lantern ford|there]]‸",
        ),
        (
            "## Lantern ford\n\nBring a lamp. ^mark-1\n\n‸",
            "[[#^mar",
            "enter",
            "## Lantern ford\n\nBring a lamp. ^mark-1\n\n[[#^mark-1]]‸",
        ),
        ("```\n‸\n```", "[[dust", "escape", "```\n[[dust‸\n```"),
    ] {
        bench.set(before);
        bench.type_text(typed);
        bench.press(keys);
        assert_eq!(bench.marked(), after, "{typed:?} {keys}");
        bench.press("escape");
        if after.contains("]]") {
            // In a cell, a typed bar has its escape.
            let bar = if before.starts_with('|') { "\\|" } else { "|" };
            let typed = before.replace('‸', &format!("{}‸", typed.replace('|', bar)));
            bench.press("ctrl-z");
            bench.expect(&typed);
        }
    }
    bench.set("By [[Dust]] and [[Verori]] ‸, not [[Dust Hollow]]");
    bench.type_text("[[");
    bench.capture("note-editor__16-notes-of-tonight__1200x800");
    // Two notes of one name say their folders, and the arrows choose.
    bench.set("Met ‸");
    bench.type_text("[[bran");
    bench.capture("note-editor__05-link-picker__1200x800");
    let names = kit::probe::names();
    for row in ["Bran · Folk", "Bran · Places"] {
        assert!(names.iter().any(|name| name == row), "{row} in {names:?}");
    }
    bench.press("down enter");
    bench.expect("Met [[Places/Bran|Bran]]‸");
    // Ctrl+K, or `[[` typed over words: the selected words are the link's label. Over a link,
    // Ctrl+K changes the target only.
    for (before, search, after) in [
        (
            "We saw «the wolf» .",
            "cinder wolf",
            "We saw [[Cinder Wolf|the wolf]]‸ .",
        ),
        ("See [[Verori|home]‸] now", "dust", "See [[Dust|home]]‸ now"),
        (
            "See [wo«lf»](https://example.org/w) now",
            "cinder wolf",
            "See [[Cinder Wolf|wolf]]‸ now",
        ),
    ] {
        for keys in ["ctrl-k", "[["] {
            bench.set(before);
            if keys == "ctrl-k" {
                bench.press(keys);
            } else if before.contains('«') {
                bench.type_text("[");
                bench.type_text("[");
            } else {
                continue;
            }
            assert!(!bench.lookup_open(), "Ctrl+K is the note's here");
            bench.press("ctrl-a");
            bench.type_text(search);
            bench.press("enter");
            assert_eq!(bench.marked(), after, "{keys} {search:?} over {before:?}");
            bench.press("ctrl-z");
            bench.expect_words(&unmark(before).0);
        }
    }
    // Brackets that were there stay, and so does Undo of the words before them.
    bench.set("At ‸ [Ash]");
    bench.type_text("dusk");
    bench.select(9..12, false);
    bench.type_text("\"");
    bench.press("ctrl-z");
    bench.type_text("[");
    bench.expect("At dusk [«Ash»]");
    bench.press("ctrl-z");
    bench.expect("At ‸ [Ash]");
    bench.set("«At dusk\n\nby the ford»");
    bench.press("ctrl-k");
    assert!(!bench.lookup_open() && bench.shows_text(super::links::LINK_SELECTION));
    // Escape keeps the words; Ctrl+K takes the search up again.
    bench.set("Met [[du‸ before dawn.");
    bench.type_text("st");
    bench.press("escape ctrl-k enter");
    bench.expect("Met [[Dust]]‸ before dawn.");
    // Tab stays in an open picker of its own field.
    bench.set("Met «Ash Tower» today");
    bench.press("ctrl-k tab tab tab shift-tab shift-tab shift-tab");
    assert!(bench.rows().is_some());
    // No note has the words: Create makes one and links it.
    bench.press("enter");
    bench.expect("Met [[Ash Tower]]‸ today");
    let made = bench.campaign().path.join("Notes/Ash Tower.md");
    assert!(made.is_file());
    bench.expect_contains("Added “Ash Tower” to the World and linked it.");
    bench.capture("note-editor__06-made-note__1200x800");
    // Ctrl+Z takes the link out and not the note, which keeps its own Undo. Redo links it again.
    bench.press("ctrl-z");
    bench.expect("Met «Ash Tower» today");
    bench.expect_contains("“Ash Tower” is still in the World.");
    bench.expect_unclipped("Undo add “Ash Tower”");
    bench.press("ctrl-shift-z");
    bench.expect_contains("Added “Ash Tower” to the World and linked it.");
    // Its link changed in the note: Undo ends, says so, and the file stays.
    bench.load("Met Ash Tower today");
    bench.expect_no_target("Undo add “Ash Tower”", "a changed link ends Undo");
    bench.expect_contains("Ash Tower");
    assert!(made.is_file());
    bench.click("Dismiss");
    // The row after Create makes an NPC, with one more press of an arrow.
    bench.set("Met ‸");
    bench.type_text("[[Edda Voss");
    let place = bench.target_starting("Create location “Edda Voss” · Locations/Edda Voss.md");
    bench.expect_unclipped(&place);
    bench.capture("note-editor__08-new-name__1200x800");
    bench.press("down enter");
    bench.expect("Met [[Edda Voss]]‸");
    let npc = bench.campaign().path.join("NPCs/Edda Voss.md");
    let words = std::fs::read_to_string(&npc).unwrap();
    assert!(words.contains("splat_type: npc"), "{words}");
    // Create by type asks for the place, and makes the note there. Its first type is active.
    bench.set("Met ‸");
    bench.type_text("[[Reed Fort");
    bench.click("Create by type…");
    bench.capture("note-editor__07-types__1200x800");
    bench.press("down enter");
    bench.expect("Met [[Reed Fort]]‸");
    assert!(
        bench
            .campaign()
            .path
            .join("Locations/Reed Fort.md")
            .is_file()
    );
    // The open list takes the names when they come.
    bench.set("By [[Dust]] ‸");
    bench.update_app(|app| app.lookup.stop_reading());
    bench.type_text("[[");
    bench.update_app(|app| app.lookup.refresh());
    bench.expect_index();
    bench.expect_unclipped("Dust · Places");
    bench.press("escape");
    // A failed read says why, and the DM can ask for it again.
    for by_key in [false, true] {
        bench.set("By [[Dust]] ‸");
        bench.update_app(|app| app.lookup.stop_reading());
        bench.type_text("[[");
        bench.expect_contains("Splat could not read the campaign’s notes: Reading stopped.");
        if by_key {
            bench.press("enter");
        } else {
            bench.capture("note-editor__23-names-unread__1200x800");
            bench.click("Try again");
        }
        bench.expect_index();
        bench.expect_unclipped("Dust · Places");
        bench.press("enter");
        bench.expect("By [[Dust]] [[Dust]]‸");
    }
    // A person says so. A row that still looks like another one says its file first.
    for path in ["Folk/Orsa.md", "Guild/Orsa.md", "Folk/Orsa Vane.md"] {
        bench.world_entry(path, "npc", "");
    }
    let reports = [
        "Reports from the watch at East",
        "Reports from the watch at West",
    ];
    for title in reports {
        bench.world_entry(&format!("Folk/{title}.md"), "npc", "");
    }
    bench.reload_index(None);
    bench.set("Met ‸");
    bench.type_text("[[orsa");
    let names = kit::probe::names();
    for row in [
        "Orsa · Folk/Orsa.md · NPC",
        "Orsa · Guild/Orsa.md · NPC",
        "Orsa Vane · NPC",
    ] {
        assert!(names.iter().any(|name| name == row), "{row} in {names:?}");
    }

    // Each title fits on its own. The detail shares the line and cuts off the end.
    bench.press("escape");
    bench.set("Read ‸");
    bench.type_text("[[reports from");
    for (key, title) in [("down", reports[1]), ("up", reports[0])] {
        bench.press(key);
        let name = format!("{title} · NPC");
        let row = bench.expect_unclipped(&name);
        let width = bench.read_window(|window, _| kit::measure::width(window, Type::Body, title));
        let inset = crate::gui::theme::ICON_SLOT + crate::gui::theme::S * 2.;
        assert!(width < row.size.width - inset);
        assert!(bench.drawn_in(row).contains('…'));
        let drawn = bench.drawn_words();
        let tips: Vec<_> = drawn.iter().filter(|(text, _)| text == &name).collect();
        assert_eq!(tips.len(), 1, "one whole name while typing: {name}");
        assert!(!tips[0].1.intersects(&row));
    }
    bench.capture_step("note-editor__link-end");
    bench.press("enter");
    bench.expect("Read [[Reports from the watch at East]]‸");

    bench.set("«reports from»");
    bench.press("ctrl-k down");
    bench.expect_contains("Ctrl+K again searches everything in Lookup.");
    bench.check_and_pick_by_mouse(
        "note-editor-selection-hint",
        &format!("{} · NPC", reports[1]),
    );
    bench.expect("[[Reports from the watch at West|reports from]]‸");
}

/// Undo of an addition takes out its file and its own link, and leaves a later one.
#[test]
fn an_addition_has_its_own_undo() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, note_words};
    let mut shell = Shell::new("note-additions", Seed::Campaign);
    new_session_on_page(&mut shell, "The gate");
    let notes = shell.campaign().path.join("Notes");
    shell.click("Note text");
    shell.press("ctrl-end enter enter");
    let before = note_words(&mut shell);
    shell.type_text("[[Ash Tower");
    shell.press("enter");
    shell.type_text(" and [[Brook Mill");
    shell.press("enter");
    assert_eq!(
        note_words(&mut shell),
        format!("{before}[[Ash Tower]] and [[Brook Mill]]")
    );
    for (width, height) in [(960., 640.), (1200., 800.)] {
        shell.resize(width, height);
        let line = shell.expect_unclipped("Window results");
        let footer = shell.expect_unclipped("Markdown");
        assert!(line.bottom() <= footer.top(), "{line:?} over {footer:?}");
        let older = shell.expect_unclipped("Earlier additions (1)");
        let undo = shell.expect_unclipped("Undo add “Brook Mill”");
        assert_eq!(older.center().y, undo.center().y);
        shell.expect_no_target("Undo add “Ash Tower”", "only the latest addition");
        shell.capture(&format!("note-results__01-added__{width}x{height}"));
    }
    shell.click("Earlier additions (1)");
    shell.click("Undo add “Ash Tower”");
    let left = format!("{before}[[Ash Tower and [[Brook Mill]]");
    assert_eq!(note_words(&mut shell), left);
    assert!(!notes.join("Ash Tower.md").exists());
    // A press there leaves the keyboard in the note, and a panel beside it gives it back.
    // The caret is at the words that came back.
    let writes_on = |shell: &mut Shell, after: &str| {
        shell.type_text(" at");
        let words = format!("{before}[[Ash Tower at and [[Brook Mill]]");
        assert_eq!(note_words(shell), words, "after {after}");
        shell.press("ctrl-z");
        assert_eq!(note_words(shell), left);
    };
    writes_on(&mut shell, "Undo");
    shell.press("ctrl-t ctrl-t");
    writes_on(&mut shell, "Trackers");
    shell.press("ctrl-t");
    shell.click("Recent actions");
    shell.press("ctrl-t");
    writes_on(&mut shell, "Recent actions");
    // The file changed since: it stays, and the line says why.
    let mill = notes.join("Brook Mill.md");
    std::fs::write(&mill, "Words from the DM.\n").unwrap();
    shell.click("Undo add “Brook Mill”");
    assert_eq!(note_words(&mut shell), left);
    assert_eq!(
        std::fs::read_to_string(&mill).unwrap(),
        "Words from the DM.\n"
    );
    shell.expect_no_target("Undo add “Brook Mill”", "a refused Undo ends");
    shell.click("Dismiss");
    // A pasted picture is saved beside the note's own files. Its Undo removes it, also when Ctrl+Z
    // took it out of the note first.
    for stepped in [false, true] {
        shell.click("Note text");
        shell.press("ctrl-end");
        shell.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_image(&sheet())));
        shell.press("ctrl-v");
        let pasted = note_words(&mut shell);
        assert!(
            pasted.starts_with(&left) && pasted.contains("/Pasted image"),
            "{pasted}"
        );
        let undo = shell.target_starting("Undo add “Pasted image");
        if stepped {
            shell.press("ctrl-z");
            assert_eq!(note_words(&mut shell), left);
            assert!(shell.has_text(|words| words.contains("” is still in ")));
        }
        shell.click(&undo);
        assert!(!shell.has_text(|words| words.contains("“Pasted image")));
        shell.press("ctrl-shift-z");
        assert_eq!(note_words(&mut shell), left);
    }
    // Redo brought the link back: the file stays with it, and the line says why.
    shell.type_text("Met at [[Fox Dale");
    shell.press("enter ctrl-z ctrl-z");
    assert_eq!(note_words(&mut shell), left);
    shell.press("ctrl-shift-z ctrl-shift-z");
    shell.click("Undo add “Fox Dale”");
    assert!(notes.join("Fox Dale.md").exists());
    let linked = format!("{left}Met at [[Fox Dale]]");
    assert_eq!(note_words(&mut shell), linked);
    shell.expect_no_target("Undo add “Fox Dale”", "a refused Undo ends");
    shell.click("Dismiss");
    shell.click("Note text");
    shell.press("ctrl-end ctrl-z ctrl-z");
    assert_eq!(note_words(&mut shell), left);
    // Ctrl+Z took the link out, and its words changed after. Undo of the file ends Redo, which
    // would link the removed file, and keeps each Ctrl+Z step.
    for (name, act, steps, after) in [
        ("Dun Moor", "ctrl-z", "ctrl-shift-z ctrl-shift-z", ""),
        ("Elm Rise", "ctrl-backspace", "ctrl-z", "[[Elm Rise"),
    ] {
        shell.type_text(&format!("[[{name}"));
        shell.press(&format!("enter ctrl-z {act}"));
        shell.click(&format!("Undo add “{name}”"));
        assert!(!notes.join(format!("{name}.md")).exists());
        shell.press(steps);
        assert_eq!(note_words(&mut shell), format!("{left}{after}"), "{act}");
    }
    // A new branch of typing no longer has the addition in its Redo history.
    shell.press("ctrl-end enter enter");
    let before = note_words(&mut shell);
    shell.type_text("[[Grey Tor");
    shell.press("enter");
    assert!(notes.join("Grey Tor.md").is_file());
    shell.press("ctrl-z ctrl-z");
    shell.expect_note(&before, "the link and its prompt are both out");
    shell.insert_text("A separate thought.");
    shell.press("ctrl-z");
    shell.expect_note(&before, "the new words wait for Redo");
    let undo = "Undo add “Grey Tor”";
    if !shell.has_target(undo) {
        shell.click("Recent actions");
    }
    shell.click(undo);
    assert!(!notes.join("Grey Tor.md").exists());
    shell.press("ctrl-shift-z");
    shell.expect_note(
        &format!("{before}A separate thought."),
        "the new Redo stays",
    );
    // At the foot of a long note the DM sees the words: clear of the line, or after it closed.
    let long = "A day on the road.\n\n".repeat(60);
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(&long));
    let note = shell.focus_note_at(long.len());
    shell.press("ctrl-end");
    shell.type_text("[[Cold Pass");
    shell.press("enter");
    shell.expect_unclipped("Undo add “Cold Pass”");
    shell.capture("note-results__02-at-the-foot__1200x800");
    shell.type_text(" is");
    let caret = shell.read_window(|_, cx| note.drawn_caret(cx));
    let caret = caret.expect("the caret is drawn");
    let line = shell.bounds("Window results");
    let clear = line.is_none_or(|line| !line.intersects(&caret));
    assert!(clear, "{line:?} over {caret:?}");
    // A note with no room to scroll ends where the result of something else comes. At the start of
    // a line a step moves the caret up or down, and not to the side.
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(&"The road.\n\n".repeat(12)));
    let note = shell.focus_note_at(0);
    shell.press("ctrl-end");
    let caret = |shell: &mut Shell| {
        let caret = shell.read_window(|_, cx| note.drawn_caret(cx));
        caret.expect("the caret is drawn")
    };
    let foot = f32::from(caret(&mut shell).center().y);
    shell.resize(1200., foot + 67.);
    shell.update_app(|app| {
        app.sessions.acts.say("moon", "The moon is up.");
        app.sessions.acts.owned_by(uuid::Uuid::nil());
    });
    let bar = shell.expect_unclipped("Window results");
    let at = caret(&mut shell);
    assert!(bar.intersects(&at), "{bar:?} is not over {at:?}");
    // The note scrolls the line clear, or the bar closes.
    shell.press("up down");
    let at = caret(&mut shell);
    let bar = shell.bounds("Window results");
    let clear = bar.is_none_or(|bar| !bar.intersects(&at));
    assert!(clear, "{bar:?} over {at:?} after a step");
    shell.expect_unclipped("Recent actions");
}

#[test]
fn pictures_and_entries_go_where_they_are_dropped() {
    let mut bench = linked("note-pictures", 1200., 800.);
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path.display().to_string()
    };
    let png = b"\x89PNG\r\n\x1a\n image";
    let (ford, mill) = (file("Ford.png", png), file("Mill.png", png));
    let gif = file("River.gif", b"GIF89a image");
    // At the drawn caret, not at the selection.
    bench.set("«Seen» by the ford.\n\n> [!note] Map\n> Here");
    let at = bench.of("ford");
    let at = bench.at(at);
    let before = bench.shell.screenshot();
    bench.hold_files(at, &[&ford]);
    let (x, y) = (f32::from(at.x).round() as u32 - 1, f32::from(at.y) as u32);
    let now = bench.shell.screenshot();
    let near = |shot: &image::RgbaImage| {
        (x - 1..x + 2)
            .map(|x| *shot.get_pixel(x, y))
            .collect::<Vec<_>>()
    };
    assert_ne!(near(&before), near(&now), "the caret of the drop is drawn");
    assert_eq!(bench.selection(), 0..4);
    let notes = bench.campaign().path.join("Notes");
    let copy = notes.join("Ford.png");
    bench.in_window(|window, cx| {
        let drop = gpui::FileDropEvent::Submit { position: at };
        window.dispatch_event(gpui::PlatformInput::FileDrop(drop), cx);
        assert!(
            !copy.exists(),
            "the drop must return before saving the image"
        );
    });
    assert_eq!(std::fs::read(&copy).unwrap(), png);
    let words = "Seen by the ![[Notes/Ford.png]]ford.\n\n> [!note] Map\n> Here";
    bench.expect_words(words);
    // Two files are one step, each on its own line, inside the callout.
    let end = words.len();
    let at = bench.at(end) - point(px(1.), px(0.));
    bench.drop_files(at, &[&ford, &mill]);
    let two = bench.words();
    assert!(
        two.starts_with(&format!("{words}![[")) && two.contains("]]\n> ![["),
        "{two}"
    );
    bench.press("ctrl-z");
    bench.expect_words(words);
    // Ctrl+Z keeps the files, and their own Undo. When the words change in another way, it ends.
    bench.expect_contains("is still in");
    bench.press("ctrl-shift-z");
    bench.load(words);
    bench.expect_unclipped("Show files");
    // Files that leave the window again, and a kind that Splat does not show.
    bench.hold_files(at, &[&mill]);
    assert!(bench.inspect(|cx| bench.note.holds_drop(cx)));
    bench.files_leave();
    assert!(!bench.inspect(|cx| bench.note.holds_drop(cx)));
    bench.drop_files(at, &[&gif]);
    bench.expect_words(words);
    bench.expect_contains("is a GIF image");
    // A list of files on the clipboard; a plain paste takes the address as words.
    let address = url::Url::from_file_path(&mill).unwrap().to_string();
    bench.set("Map: «here»");
    bench.clip(ClipboardItem::new_string(address.clone()));
    // A move before the save finishes must not replace either the old or the new selection.
    bench.type_then_press_unsettled("", "ctrl-v left");
    bench.expect("Map: ‸here");
    bench.expect_contains("The note or the selection changed.");
    bench.click(Query::child("note-editor", "attach-dismiss", "Dismiss"));
    bench.select(5..5, false);
    assert!(!bench.has_text(|s| s.contains("The note or the selection changed.")));
    // The next words and the keyboard both belong to the DM.
    let paste = |window: &mut Window, cx: &mut App| {
        let key = gpui::Keystroke::parse_with_os("ctrl-v", cx.platform_info().os).unwrap();
        window.dispatch_keystroke(key, cx);
    };
    bench.in_window(|window, cx| {
        paste(window, cx);
        let caption = gpui::Keystroke {
            modifiers: Modifiers::default(),
            key: "ford".into(),
            key_char: Some("Ford ".into()),
        };
        window.dispatch_keystroke(caption, cx);
    });
    bench.expect("Map: Ford ‸here");
    bench.expect_contains("The note or the selection changed.");
    bench.set("Map: ‸here");
    let next = bench.expect_unclipped("Next control").center();
    bench.in_window(|window, cx| {
        paste(window, cx);
        for input in pointer::click(next, MouseButton::Left, Modifiers::default(), 1) {
            window.dispatch_event(input, cx);
        }
    });
    bench.expect_words("Map: here");
    bench.expect_contains("The keyboard moved away from the note.");
    assert!(
        !bench.focused(),
        "the paste must not take the keyboard back"
    );
    bench.capture("note-image-focus__1200x800");
    assert!(!notes.join("Mill 1.png").exists(), "no stray copy");
    assert_eq!(std::fs::read(notes.join("Mill.png")).unwrap(), png);
    bench.select(5..9, false);
    bench.press("ctrl-v");
    let pasted = bench.words();
    assert!(
        pasted.starts_with("Map: ![[") && pasted.ends_with(".png]]"),
        "{pasted}"
    );
    bench.press("ctrl-z");
    bench.expect("Map: «here»");
    bench.press("ctrl-shift-v");
    bench.expect_words(&format!("Map: {address}"));
    // A picture over a hidden comment would take the comment out: nothing goes in.
    let hidden = "M%%secret%%ara";
    bench.set(&mark(hidden, 0..hidden.len()));
    bench.clip(ClipboardItem::new_image(&sheet()));
    bench.press("ctrl-v");
    bench.expect_words(hidden);
    // Right of a wrapped row, the caret of the drop is at the end of that row.
    let long = "The road goes past the mill and the inn. ".repeat(6);
    bench.set(&format!("‸{long}"));
    let row = bench.at(0);
    let at = point(row.x + px(485.), row.y);
    let note = bench.note.clone();
    let drop = bench.inspect(|cx| note.0.read(cx).drop_target(at, cx));
    let caret = drop.expect("a place for the drop").1;
    assert!(caret.top() < row.y && row.y < caret.bottom() && caret.left() > row.x + px(300.));
}

#[test]
fn a_scrolling_command_hint_leaves_the_next_command_visible() {
    let mut bench = linked("note-command-hint", 1200., 800.);
    bench.set("Met\n\n‸");
    bench.type_text("/");
    bench.press("up up");
    let image = bench.target_starting("Image from a file");
    bench.expect_unclipped(&image);
    bench.check_and_pick_by_mouse(
        "note-editor-command-hint",
        "Generate NPC · Roll a new NPC and link it",
    );
    bench.expect_unclipped("NPC name");
}

#[test]
fn slash_commands() {
    let mut bench = linked("note-commands", 1200., 800.);
    bench.set("Met ‸");
    bench.type_text("and/");
    assert_eq!(bench.rows(), None, "a slash in a word is a slash");
    bench.type_text(" /");
    bench.capture("note-editor__08-commands__1200x800");
    for command in ["Link a note", "Generate NPC", "Image from a file…"] {
        assert!(
            bench.has_target(command) || bench.shows_text(command),
            "{command}"
        );
    }
    // A format needs a line of its own.
    bench.type_text("lin");
    assert_eq!(bench.rows(), Some(1));
    bench.press("enter");
    bench.expect_words("Met and/ [[");
    bench.type_text("dust");
    bench.press("enter");
    bench.expect_words("Met and/ [[Dust]]");
    // The first row is active before the first letter.
    bench.set("Met ‸");
    bench.type_text("/");
    bench.press("enter");
    bench.expect_words("Met [[");
    bench.press("escape");
    // Each format writes its Markdown on the line, and Undo gives the command back.
    for (typed, words) in [
        ("/h2", "Met\n\n## Road\n\nLeft"),
        ("/bull", "Met\n\n- Road\n\nLeft"),
        ("/num", "Met\n\n1. Road\n\nLeft"),
        ("/task", "Met\n\n- [ ] Road\n\nLeft"),
        ("/quote", "Met\n\n> Road\n\nLeft"),
        ("/secret", "Met\n\n> [!secret]\n> Road\n\nLeft"),
        ("/div", "Met\n\n---\n\nRoad\n\nLeft"),
    ] {
        bench.set("Met\n‸\nLeft");
        bench.type_text(typed);
        assert_eq!(bench.rows(), Some(1), "{typed}");
        bench.press("enter");
        bench.type_text("Road");
        bench.expect_words(words);
        bench.press("ctrl-z ctrl-z");
        bench.expect_words(&format!("Met\n{typed}\nLeft"));
    }
    bench.set("Met\n\n‸");
    bench.type_text("/");
    bench.press("up");
    bench.capture("note-editor__11-formats__1200x800");
    bench.press("escape");
    // A typed entry: its card has the name and the place.
    bench.set("At ‸");
    bench.type_text("/loc");
    bench.press("enter");
    bench.type_text("Glass Fort");
    bench.capture("note-editor__09-create__1200x800");
    bench.press("enter");
    bench.expect_words("At [[Glass Fort]]");
    assert!(
        bench
            .campaign()
            .path
            .join("Locations/Glass Fort.md")
            .is_file()
    );
    // The error of a failed write stays while the DM edits the name.
    let root = bench.campaign().path;
    for (command, folder, field) in [
        ("/org", "Organizations", "Organization name"),
        ("/gen", "NPCs", "NPC name"),
    ] {
        let folder = root.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let free = std::fs::metadata(&folder).unwrap().permissions();
        let mut locked = free.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&folder, locked).unwrap();
        bench.set("At ‸");
        bench.type_text(command);
        bench.press("enter");
        bench.replace_in(field, "Glass");
        bench.press("enter");
        bench.expect_contains("has no permission to");
        bench.replace_in(field, "Glassy");
        bench.expect_contains("has no permission to");
        std::fs::set_permissions(&folder, free).unwrap();
        bench.press("escape");
    }
    bench.click("Resume NPC");
    bench.click("Discard");
    // An NPC draft waits for the DM, also after its card closes or goes.
    bench.set("Met ‸");
    bench.type_text("/gen");
    bench.press("enter");
    bench.replace_in("NPC name", "Mey Thistle");
    bench.capture("note-editor__10-npc__1200x800");
    bench.press("escape");
    bench.click("Resume NPC");
    bench.click("Discard");
    bench.click("Undo discard of Mey Thistle");
    // Save finds a collision before the index does. A refresh must release
    // the button when the other file leaves, without editing the name.
    let file = root.join("NPCs/Mey Thistle.md");
    std::fs::write(&file, "Another Mey").unwrap();
    bench.click("NPC name");
    bench.press("enter");
    bench.expect_contains("already exists");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Another Mey");
    bench.reload_index(None);
    bench.expect_contains("already exists");
    std::fs::remove_file(&file).unwrap();
    bench.reload_index(None);
    bench.expect_contains("Will save NPCs/Mey Thistle.md");
    bench.click("Save NPC");
    bench.expect_words("Met [[Mey Thistle]]");
    assert!(bench.campaign().path.join("NPCs/Mey Thistle.md").is_file());
}

#[test]
fn tables_by_the_keys() {
    let mut bench = Bench::new("note-tables");
    let original = "Before\n\n‸\n\nAfter";
    bench.set(original);
    bench.type_text("/4x");
    assert!(bench.shows_text("Type the number of columns."));
    bench.type_text("3");
    assert!(bench.shows_text("4 rows × 3 columns"));
    bench.press("enter");
    let row = "|  |  |  |\n";
    bench.expect_words(&format!(
        "Before\n\n{row}| --- | --- | --- |\n{row}{row}{row}\nAfter"
    ));
    bench.press("ctrl-z");
    bench.expect_words("Before\n\n/4x3\n\nAfter");
    bench.press("ctrl-shift-z");
    // Tab and Enter go from cell to cell; a bar in a cell is escaped.
    bench.type_text("Watch");
    bench.press("tab");
    bench.type_text("Post");
    bench.press("enter");
    bench.type_text("A|B");
    assert!(
        bench
            .words()
            .contains("| Watch | Post |  |\n| --- | --- | --- |\n|  | A\\|B |  |")
    );
    bench.press("shift-tab");
    assert_eq!(bench.cell(), Some((1, 0)));
    let table = "| Post | Watch |\n| --- | --- |\n| East | L‸ate |";
    bench.keys(&[
        (
            table,
            "ctrl-alt-down",
            "| Post | Watch |\n| --- | --- |\n| East | Late |\n| ‸ |  |",
        ),
        (
            table,
            "ctrl-alt-right",
            "| Post | Watch | ‸ |\n| --- | --- | --- |\n| East | Late |  |",
        ),
        (
            table,
            "ctrl-b",
            "| Post | Watch |\n| --- | --- |\n| East | L‸ate |",
        ),
        (
            table,
            "tab",
            "| Post | Watch |\n| --- | --- |\n| East | Late |\n| ‸ |  |",
        ),
        (
            table,
            "enter",
            "| Post | Watch |\n| --- | --- |\n| East | Late |\n|  | ‸ |",
        ),
        ("| Po‸st |\n| --- |", "enter", "| Post |\n| --- |\n| ‸ |"),
        (
            "> | Post |\n> | --- |\n> | La‸te |",
            "enter",
            "> | Post |\n> | --- |\n> | Late |\n> | ‸ |",
        ),
    ]);
    // A short row in the middle ends at its last cell.
    bench.set("‸Dusk\n\n| A | B |\n| --- | --- |\n| C |\n| D | E |");
    let short = bench.cell_at("C");
    bench.click_at(short);
    bench.press("tab");
    assert_eq!(bench.cell(), Some((2, 0)));
    // Up, Down and Enter stop at the last cell of the short row.
    for (from, key) in [("B", "down"), ("B", "enter"), ("E", "up")] {
        let from = bench.cell_at(from);
        bench.click_at(from);
        bench.press(key);
        assert_eq!(bench.cell(), Some((1, 0)), "{key}");
    }
    // Enter in an empty last row ends the table: the next words are a paragraph under it, in the
    // same quote or item.
    let plain = table.replace('‸', "");
    let [quote, item] = ["> ", "  "].map(|lead| plain.replace('\n', &format!("\n{lead}")));
    for (above, below, typed) in [
        (plain.clone(), "", "\n\nGold."),
        (plain.clone(), "\n", "\n\nGold.\n"),
        (plain.clone(), "\n\nAt dawn", "\n\nGold.\n\nAt dawn"),
        (plain.clone(), "\n# Dawn", "\n\nGold.\n\n# Dawn"),
        (format!("> {quote}"), "", "\n>\n> Gold."),
        (format!("- Elm\n\n  {item}"), "", "\n\n  Gold."),
    ] {
        let words = format!("Dusk\n\n{above}{below}");
        let after = format!("Dusk\n\n{above}{typed}");
        bench.set(&format!("‸{words}"));
        let late = bench.cell_at("Late");
        bench.click_at(late);
        bench.press("enter enter");
        bench.type_text("Gold.");
        bench.expect_words(&after);
        bench.press("ctrl-z ctrl-z");
        assert_eq!(bench.cell(), Some((2, 1)), "one step gives the row back");
        bench.press("ctrl-y");
        bench.type_text("Gold.");
        bench.expect_words(&after);
        bench.press("ctrl-z ctrl-z ctrl-z");
        bench.expect_words(&words);
    }
    // Below a table that ends the note is a line to write on, and the way back is the last cell.
    for end in ["", "\n"] {
        let words = format!("Dusk\n\n{plain}{end}");
        for way in ["down", "ctrl-end", "a press"] {
            bench.set(&format!("‸{words}"));
            let late = bench.cell_at("Late");
            bench.click_at(late);
            match way {
                "a press" => bench.click_at(late + point(px(0.), px(80.))),
                keys => bench.press(keys),
            }
            assert_eq!(bench.cell(), None, "{way} after {words:?}");
            bench.press("backspace");
            assert_eq!(bench.cell(), Some((1, 1)), "{way} after {words:?}");
            bench.press("down down");
            bench.expect_words(&words);
            bench.type_text("Gold.");
            bench.expect_words(&format!("Dusk\n\n{plain}\n\nGold."));
        }
    }
    // What cannot be done says why.
    bench.set("‸Before\n\n| Post | Watch |\n| --- | --- |\n| East |");
    let post = bench.cell_at("Post");
    bench.click_at(post);
    bench.press("ctrl-alt-up");
    assert!(bench.shows_text("The header must stay first."));
    bench.press("ctrl-alt-right");
    assert!(bench.shows_text("Edit uneven rows as Markdown."));
    // Two lines cannot go into one cell: the DM chooses.
    bench.set(table);
    bench.clip(ClipboardItem::new_string("North\nRoad".into()));
    bench.press("end ctrl-v");
    assert!(bench.shows_text("A cell holds one line."));
    bench.expect_unclipped("Edit table as Markdown");
    bench.click("Paste as one line");
    bench.expect_words(&table.replace("L‸ate", "LateNorth Road"));
    // A column grows with the words while there is room, and keeps its width until the caret
    // leaves the table.
    bench.set("| Post | Watch |\n| --- | --- |\n| East | Late |\n\nAf‸ter");
    let east = bench.cell_at("East");
    bench.click_at(east);
    let (late, after) = (bench.cell_at("Late"), bench.cell_at("After"));
    bench.press("end");
    bench.type_text(" gate by the old tower");
    bench.capture("note-table__03-column-grows__1200x800");
    let grown = bench.cell_at("Late");
    assert!(grown.x > late.x && bench.cell_at("After") == after);
    bench.press("ctrl-backspace ctrl-backspace");
    assert_eq!(bench.cell_at("Late"), grown);
    // The words of a wide cell take its column, also while they are edited.
    let run = "oak elm fir ash ".repeat(9);
    let words = format!("Lead\n\n| Post | Trees |\n| --- | --- |\n| East | {run} |\n\nAfter");
    for width in [520., 1100.] {
        bench.size.set((width, 560.));
        bench.load(&words);
        bench.select(0..0, false);
        let after = bench.cell_at("After");
        let trees = bench.text_bounds(|drawn| drawn == run.trim_end());
        bench.click_at(trees.expect("the wide cell").center());
        assert_eq!(bench.cell(), Some((1, 1)));
        if width == 1100. {
            bench.capture("note-table__04-wide-cell__1200x800");
        }
        assert_eq!(bench.cell_at("After"), after, "at {width}");
    }
    bench.load("The ==ice== is thin.\n\n| Post | Signal |\n| --- | --- |\n| ==North== gate | Two ==long bells== |\n\nAfter");
    bench.select(0..0, false);
    let picture = bench.capture_pixels("note-table__05-highlight__1200x800");
    let scale = picture.width() as f32 / 1200.;
    // Above the signs, where only the ground of the words can show.
    let ground = |bench: &mut Bench, words: &str| {
        let cell = bench.text_bounds(|drawn| drawn == words);
        let at = cell.expect("the cell").origin + point(px(3.), px(3.));
        *picture.get_pixel(
            (f32::from(at.x) * scale) as u32,
            (f32::from(at.y) * scale) as u32,
        )
    };
    let marked = ground(&mut bench, "==North== gate");
    let plain = ground(&mut bench, "Two ==long bells==");
    assert_ne!(marked, plain, "a cell at rest has the mark colour");
}

#[test]
fn tables_by_the_mouse() {
    let mut bench = linked("note-table-mouse", 960., 800.);
    let words = "Tonight\n\n| Watch | Post | Signal |\n| :--- | --- | ---: |\n| First | North gate | Bell |\n| Second | East gate | Torch |\n\nAt dawn";
    bench.load(words);

    let (gate, heading) = (bench.cell_at("North gate"), bench.cell_at("Watch"));
    let dawn = bench.cell_at("At dawn");
    bench.click_at(gate);
    assert_eq!(
        (bench.cell(), bench.cell_at("At dawn")),
        (Some((1, 1)), dawn)
    );
    // A drag over letters of a closed cell selects them.
    bench.click_at(dawn);
    let north = bench.text_bounds(|drawn| drawn == "North gate").unwrap();
    let bell = bench.text_bounds(|drawn| drawn == "Bell").unwrap();
    let ground = |bench: &mut Bench, shot: &str| {
        let picture = bench.capture_pixels(shot);
        let scale = picture.width() as f32 / 960.;
        [north, bell].map(|cell| {
            let at = cell.origin + point(px(2.), px(2.));
            let [x, y] = [at.x, at.y].map(|at| (f32::from(at) * scale) as u32);
            *picture.get_pixel(x, y)
        })
    };
    let rest = ground(&mut bench, "note-table-mouse__01-rest__960x800");
    bench.hold_and_move(point(north.left() + px(1.), gate.y), gate);
    let held = ground(&mut bench, "note-table-mouse__02-drag-in-a-cell__960x800");
    assert!(held[0] != rest[0] && held[1] == rest[1], "only its letters");
    bench.release(gate);
    let (from, letters) = (bench.of("North gate"), bench.selection());
    assert!(
        letters.start == from && (from + 6..from + 10).contains(&letters.end),
        "{letters:?} from {from}"
    );
    bench.click_at(gate);
    // A drag out of the open cell, to its side, goes to the end of the cell.
    let (from, end) = (bench.selection().start, bench.of(" | Bell"));
    let side = bench.cell_at("Bell") - point(px(0.), px(6.));
    bench.drag(gate, side);
    assert!(bench.of("gate |") < from && from < end);
    assert_eq!(bench.selection(), from..end);
    bench.click_at_count(gate, 1);
    bench.click_at_count(gate, 2);
    bench.press("ctrl-b");
    bench.expect_words(&words.replace("gate | Bell", "**gate** | Bell"));
    bench.press("ctrl-z");
    // A press beside the table goes to the nearest cell of the row.
    for (row, open, left, right) in [
        ("First", false, (1, 0), (1, 2)),
        ("Second", true, (2, 0), (2, 2)),
        ("First", true, (1, 0), (1, 2)),
    ] {
        let y = bench.cell_at(row).y;
        let frame = bench.expect_bounds("Note editor", "the frame");
        for (x, cell) in [
            (frame.left() + px(3.), left),
            (frame.right() - px(3.), right),
        ] {
            bench.click_at(if open { gate } else { dawn });
            bench.click_at(point(x, y));
            assert_eq!(bench.cell(), Some(cell), "{row}");
        }
    }
    // A drag from there has the whole row.
    bench.select(0..0, false);
    let y = bench.cell_at("Bell").y;
    let frame = bench.expect_bounds("Note editor", "the frame");
    let margin = frame.right() - px(3.);
    let [tonight, row, next, at_dawn] =
        ["night", "| First", "\n| Second", "dawn"].map(|words| bench.of(words));
    let [above, below] = [tonight, at_dawn].map(|at| bench.at(at));
    let (left, right) = (point(frame.left() + px(3.), y), point(margin, y));
    for (side, open) in [(left, false), (left, true), (right, false), (right, true)] {
        for (outside, selected) in [(above, tonight..next), (below, row..at_dawn)] {
            bench.select(0..0, false);
            bench.click_at(if open { gate } else { dawn });
            bench.drag(side, outside);
            assert_eq!(
                bench.selection(),
                selected,
                "{open}: {side:?} to {outside:?}"
            );
        }
    }
    bench.select(0..0, false);
    // A drag ends at the letter of the open heading directly above a table.
    let bells = "Ring the bell and wait. ".repeat(12);
    let mut tall = linked("note-table-tall-row", 960., 800.);
    tall.load(&format!(
        "## Tonight\n| Post | Signal |\n| --- | --- |\n| North gate | {bells}|\n\nAt dawn"
    ));
    tall.click_word("Tonight");
    let [tonight, at_dawn] = ["night", "dawn"].map(|words| tall.of(words));
    let [above, below] = [tonight, at_dawn].map(|at| tall.at(at));
    tall.drag(below, above);
    assert_eq!(tall.selection(), tonight..at_dawn);
    // One out of the open cell, down to the last line of its neighbour, goes to the end of the cell.
    tall.select(0..0, false);
    let [post, bell] =
        ["North gate", bells.trim_end()].map(|words| tall.text_bounds(|drawn| drawn == words));
    let post = post.expect("the open cell").origin + point(px(12.), px(8.));
    let bell = bell.expect("the tall cell").bottom_right() - point(px(20.), px(4.));
    tall.click_at(post);
    let (from, end) = (tall.selection().start, tall.of(" | Ring"));
    tall.drag(post, bell);
    assert_eq!((from < end, tall.selection()), (true, from..end));
    // The open cell counts only on its own row.
    let mut short = linked("note-table-short-row", 960., 800.);
    short.load("| Watch | Post |\n| --- | --- |\n| First |\n| Second | East |");
    let (east, y) = (short.cell_at("East"), short.cell_at("First").y);
    short.click_at(east);
    short.click_at(point(margin, y));
    let end = short.of(" |\n| Second");
    assert_eq!((short.cell(), short.selection()), (Some((1, 0)), end..end));
    // A link to no note keeps its dots in a cell that is drawn, open and left.
    let mut link = linked("note-table-missing", 960., 800.);
    link.load("| Post | Watch |\n| --- | --- |\n| [[Nowhere]] | First |\n\nAt dawn");
    let (cell, dawn) = (link.cell_at("Nowhere"), link.cell_at("At dawn"));
    for (at, open) in [(dawn, None), (cell, Some((1, 0))), (dawn, None)] {
        link.click_at(at);
        assert_eq!(link.cell(), open);
        let dots = match open {
            Some(_) => link.dotted("Nowhere"),
            None => {
                let drawn = link.text_bounds(|drawn| drawn == "Nowhere");
                link.has_missing_mark(drawn.expect("the cell is drawn"))
            }
        };
        assert!(dots, "{open:?}");
    }
    // A right click opens its cell, and the one menu there has the clipboard too.
    let first = bench.text_bounds(|drawn| drawn == "First");
    let first = first.expect("the first cell");
    let first = point(first.left() + px(12.), first.center().y);
    let right = pointer::click(first, MouseButton::Right, Modifiers::default(), 1);
    bench.pointer_batch(right.into());
    assert_eq!(bench.cell(), Some((1, 0)));
    let (word, caret) = (bench.of("First"), bench.selection().start);
    assert!(word < caret && caret < word + "First".len());
    bench.expect_unclipped("Delete row");
    bench.clip("Gold".to_owned());
    bench.click("Paste");
    let (before, after) = words.split_at(caret);
    bench.expect_words(&format!("{before}Gold{after}"));
    assert_eq!(bench.cell(), Some((1, 0)));
    bench.press("ctrl-z");
    bench.expect_words(words);
    // The menu of a cell: each act is one step.
    for (action, gone, stays) in [
        ("Delete row", "First", "Second"),
        ("Delete column", "Post", "Signal"),
        (
            "Insert column left",
            "| Watch | Post",
            "| First |  | North gate |",
        ),
        ("Insert row above", "---: |\n| First", "|  |  |  |\n| First"),
    ] {
        bench.click_at(gate);
        bench.press("shift-f10");
        bench.expect_unclipped(action);
        bench.click(action);
        let now = bench.words();
        assert!(
            !now.contains(gone) && now.contains(stays),
            "{action}: {now}"
        );
        bench.press("ctrl-z");
        bench.expect_words(words);
    }
    bench.click_at(gate);
    bench.press("shift-f10");
    bench.capture("note-table__01-menu__960x800");
    bench.press("escape");
    // The strips between rows and columns, and after the last.
    let hover = |bench: &mut Bench| bench.pointer_batch(vec![pointer::hover(heading)]);
    hover(&mut bench);
    bench.capture("note-table__02-hover__960x800");
    bench.click("Insert row below row 1");
    assert!(
        bench
            .words()
            .contains("| :--- | --- | ---: |\n|  |  |  |\n| First")
    );
    bench.click("Add row");
    assert_eq!(bench.cell(), Some((4, 0)));
    bench.click("Add column");
    assert_eq!(bench.cell(), Some((0, 3)));
    hover(&mut bench);
    bench.click("Insert column to the right of column 1");
    assert_eq!(bench.cell(), Some((0, 1)));
    bench.press("shift-f10");
    bench.click("Edit table as Markdown");
    assert_eq!(bench.cell(), None);
    // A link's label in a cell: its bar is escaped.
    let table = "| Country |\n| --- |\n| [[Ver‸ori]] |";
    bench.set(table);
    bench.press("shift-f10");
    bench.click("Edit label");
    bench.type_text("Home");
    bench.expect_words(&table.replace("Ver‸ori", r"Verori\|Home"));
    // The open cell grows over several rows, and the next row makes room.
    let wide = format!(
        "Tonight\n\n| Post | {} |\n| --- | --- |\n| [Gate](https://example.org/long/destination/behind/a/short/label) | East |\n| Next | West |",
        "Destination".repeat(20)
    );
    bench.set(&format!("‸{wide}"));
    let gate = bench.cell_at("Gate");
    bench.click_at(gate);
    bench.press("end");
    let caret = bench.inspect(|cx| bench.note.drawn_caret(cx).expect("the caret"));
    let next = bench.text_bounds(|s| s == "Next").unwrap();
    let west = bench.text_bounds(|s| s == "West").unwrap();
    assert!(next.top() == west.top() && caret.bottom() <= next.top());

    // Dragging below the visible rows must not open or select the cell there.
    let row = "| Dusk | North | East | South | West | Gate | Tower | Bridge |\n";
    let long = format!(
        "Tonight\n\n| Watch | North guard | East guard | South guard | West guard | Gate guard | Tower guard | Bridge guard |\n|---|---|---|---|---|---|---|---|\n{}",
        row.repeat(40)
    );
    bench.set(&format!("‸{long}"));
    let column = bench.inspect(|cx| bench.note.scroll(cx));
    let before = bench.marked();
    crate::gui::pages::reader::tests::drag_table(&mut bench, &column, "Bridge guard");
    assert_eq!(bench.cell(), None);
    assert_eq!(bench.marked(), before);
    bench.capture_step("note-table-last-column");
}

#[test]
fn menus_of_a_link_and_of_selected_words() {
    let mut bench = linked("note-menus", 960., 1080.);
    let words = "[[Verori]]\n\nAt dusk";
    bench.load(words);
    let row = bench.expect_unclipped(Query::link("Verori"));
    let link = point(row.left() + px(6.), row.center().y);
    bench.pointer_batch(pointer::click(link, MouseButton::Right, Modifiers::default(), 1).into());
    for action in [
        "Follow link",
        "Open beside",
        "Edit label",
        "Change link",
        "Remove link",
        "Cut",
        "Copy",
        "Paste",
        "Paste as plain text",
        "Select all",
    ] {
        assert!(
            bench.expect_unclipped(action).top() >= row.bottom() - px(2.),
            "{action}"
        );
    }
    bench.capture("note-menus__01-link__960x1080");
    bench.click("Edit label");
    bench.type_text("Home");
    bench.expect_words("[[Verori|Home]]\n\nAt dusk");
    // The open link says how to follow it; a click only places the caret.
    let home = bench.of("Home") + 1;
    let home = bench.at(home);
    bench.pointer_batch(vec![pointer::hover(home)]);
    bench.wait(Duration::from_millis(800));
    assert!(bench.shows_text(super::state::LINK_HINT));
    bench.click_at(home);
    assert!(!bench.lookup_open());
    bench.press("ctrl-enter");
    assert!(bench.lookup_open());
    bench.update_app(|app| app.lookup.close());
    let key = bench.update(|_, _, cx| Modifiers::secondary_key(cx));
    bench.click_at_with(home, key);
    assert!(bench.lookup_open());
    bench.update_app(|app| app.lookup.close());
    bench.press("shift-f10");
    bench.click("Remove link");
    bench.expect_words("Home\n\nAt dusk");
    bench.press("ctrl-z");
    bench.expect_words("[[Verori|Home]]\n\nAt dusk");
    // The click that follows a link leaves the caret and the selected words.
    let selected = "At «dusk» in [[Verori]].";
    bench.set(selected);
    let link = bench.of("Verori") + 2;
    let link = bench.at(link);
    bench.click_at_with(link, key);
    assert!(bench.lookup_open());
    bench.update_app(|app| app.lookup.close());
    bench.expect(selected);
    // A web address is a link as it stands.
    bench.set("See https://a.exam‸ple/map.");
    bench.screen_reader();
    bench.press("shift-f10");
    bench.expect_accessible_focus("Follow link");
    bench.expect_unclipped("Follow link");
    bench.expect_no_target("Remove link", "an address has no marks to take away");
    bench.press("escape");
    bench.expect_accessible_focus("Note editor");
    let address = bench.of("example");
    let address = bench.at(address);
    bench.pointer_batch(vec![pointer::hover(address)]);
    bench.wait(Duration::from_millis(800));
    assert!(bench.shows_text(super::state::LINK_HINT));
    bench.set("See https://a.example/map‸");
    bench.type_text(" now");
    bench.expect("See https://a.example/map now‸");
    // A link to no note offers to choose one.
    bench.set("See [[Now‸here]].");
    let link = bench.of("Nowhere") + 1;
    let link = bench.at(link);
    bench.pointer_batch(vec![pointer::hover(link)]);
    bench.wait(Duration::from_millis(800));
    assert!(bench.shows_text(super::state::CHOOSE_HINT));
    bench.press("shift-f10");
    bench.expect_no_target("Follow link", "there is nothing to follow");
    bench.press("escape ctrl-enter");
    bench.expect_unclipped("Choose existing");
    bench.press("escape");
    // The paragraph with the caret draws its links and marks as the others do: no word moves.
    bench.load(
        "See [[Nowhere]] and [[Verori]] at the ==old== mill. Read [[Guide.pdf|the guide]].\n\nAsh",
    );
    let places = ["Nowhere", "Verori", "old", "mill"].map(|word| bench.of(word));
    let looks = [("Ash", "09-links-drawn"), ("mill", "10-links-open")].map(|(word, name)| {
        bench.click_word(word);
        bench.capture(&format!("note-menus__{name}__960x1080"));
        let guide = bench.of("the guide");
        let [from, to] = [guide, guide + "the guide".len()].map(|at| bench.at(at));
        let area = Bounds::from_corners(from - point(px(0.), px(8.)), to + point(px(0.), px(8.)));
        let picture = bench.screenshot();
        let c = crate::gui::theme::colors();
        assert!(
            bench.paints(&picture, area, c.text),
            "{name}: plain handout label"
        );
        assert!(
            !bench.paints(&picture, area, c.accent),
            "{name}: handout in link colour"
        );
        let dots = ["Nowhere", "Verori"].map(|word| bench.dotted(word));
        assert_eq!(
            dots,
            [true, false],
            "{name}: only the missing note has dots"
        );
        let lines = bench.read_window(|window, _| window.painted_underlines().len());
        (places.map(|at| bench.at(at).x), lines)
    });
    let [(drawn, lines), (open, open_lines)] = looks;
    assert_eq!((lines, open_lines), (1, 1), "only the good link has a line");
    let moved = drawn
        .iter()
        .zip(open.iter())
        .any(|(a, b)| (*a - *b).abs() > px(1.));
    assert!(!moved, "{drawn:?} {open:?}");
    // Selected words.
    bench.set("At «dusk»");
    bench.right("dusk");
    for action in [
        "Bold",
        "Italic",
        "Link",
        "Cut",
        "Copy",
        "Paste",
        "Select all",
    ] {
        bench.expect_unclipped(action);
    }
    let picture = bench.capture_pixels("note-menus__02-selection__960x1080");
    let selected = bench.selection();
    for byte in [selected.start, selected.end] {
        let at = bench.at(byte);
        let inset = point(px(4.), px(4.));
        let edge = Bounds::from_corners(at - inset, at + inset);
        assert!(
            bench.paints(&picture, edge, crate::gui::theme::colors().accent_fill),
            "the menu keeps both ends of the selection"
        );
    }
    bench.click("Bold");
    bench.expect("At **«dusk»**");
    bench.press("shift-f10");
    bench.expect_unclipped("Bold (checked)");
    bench.click("Copy");
    bench.expect_clipboard("dusk", "Copy in the menu");
    bench.press("shift-f10");
    bench.click("Link");
    assert!(bench.rows().is_some());
    bench.press("escape");
    // A link to no note and a link in a closed cell have the rows of the link too.
    let words =
        "At dusk\n\nTo [[Nowhere]].\n\n| Post |\n| --- |\n| [[Verori]] |\n| [[Elsewhere]] |";
    for (word, row, after) in [
        ("Nowhere", "Change link", "[[Nowhere]]"),
        ("Verori", "Edit label", r"[[Verori\|Home]]"),
        ("Elsewhere", "Remove link", "Elsewhere"),
    ] {
        bench.set(&format!("‸{words}"));
        if word == "Nowhere" {
            bench.right(word);
        } else {
            // On the word itself: the cell can be wider.
            let drawn = bench.text_bounds(|drawn| drawn == word).unwrap();
            bench.right_at(point(drawn.left() + px(6.), drawn.center().y));
        }
        for row in ["Edit label", "Change link", "Remove link"] {
            assert!(bench.has_target(row), "{row} for {word}");
        }
        bench.click(row);
        match row {
            "Edit label" => bench.type_text("Home"),
            "Change link" => {
                assert!(bench.rows().is_some());
                bench.press("escape");
            }
            _ => {}
        }
        bench.expect_words(&words.replace(&format!("[[{word}]]"), after));
    }
    // The empty space after a link at the end of its line is not the link.
    bench.set("Ask at [[Nowhere]]\n\nAt dusk\n\nRain‸");
    let end = bench.cell_at("At dusk");
    let line = bench.of("Ask") + 1;
    let line = bench.at(line);
    bench.right_at(point(end.x, line.y));
    bench.expect_unclipped("Paste");
    bench.expect_no_target("Remove link", "the press is far from the link");
    bench.press("escape");
    // F1 lists the note's keys.
    bench.press("f1");
    for row in super::KEYS.iter() {
        assert!(bench.shows_text(row.words), "{} is in F1", row.words);
    }
    bench.capture("note-menus__03-keys__960x1080");
}

#[test]
fn spelling_marks_and_corrections() {
    let mut bench = Bench::over(Shell::new("note-spelling", Seed::Campaign));
    // The table with a die is only read, so its wrong word has no mark.
    let words = "Cross the **brdge**. `zzcode` [gate](zzurl) 2d20\n\nFind Zyrrith.\n\n| Watch |\n| --- |\n| brdge |\n\n<!-- splat:rolls key=gift dice=1d6 -->\n\n| d6 | Gift |\n| --- | --- |\n| 1-6 | A pyppe |";
    bench.load(words);
    assert_eq!(wavy(&mut bench), 0, "the DM only reads");
    bench.click_word("Cross");
    assert_eq!(wavy(&mut bench), 3, "two words of prose and one cell");
    // A word that the DM still writes is not wrong yet. It is when the caret leaves it.
    bench.press("ctrl-home");
    for (typed, marks) in [("mons", 3), ("ter", 3), (" brigd", 3), (" ", 4)] {
        bench.type_text(typed);
        assert_eq!(wavy(&mut bench), marks, "after {typed:?}");
    }
    bench.press("left left backspace");
    assert_eq!(wavy(&mut bench), 3, "also in the middle of a word");
    bench.press("left ctrl-home");
    assert_eq!(wavy(&mut bench), 4, "the caret left it");
    // A space in the middle of the letters ends the word before it, and the one after it is whole.
    for words in ["Cross the‸brdge", "Cross the«  »brdge"] {
        bench.set(words);
        bench.type_text(" ");
        assert_eq!(wavy(&mut bench), 1, "a space parts the words");
    }
    // A paste is finished. So is a typed word when the keyboard goes away and comes back.
    bench.set("Cross ‸");
    bench.clip(ClipboardItem::new_string("the brdge".into()));
    bench.press("ctrl-v");
    assert_eq!(wavy(&mut bench), 1, "a paste is no typing");
    bench.set("Cross ‸");
    bench.type_text("brdge");
    assert_eq!(wavy(&mut bench), 0);
    bench.press("ctrl-f");
    bench.press("escape");
    assert_eq!(wavy(&mut bench), 1, "the keyboard was away");
    // The first right click offers the correction: of a word just typed, and with no keyboard before.
    bench.set("Cross ‸");
    bench.type_text("brdge");
    bench.right("brdge");
    bench.click("bridge");
    bench.expect_words("Cross bridge");
    bench.load("Cross brdge");
    bench.click("Next control");
    bench.right("brdge");
    bench.click("bridge");
    bench.expect_words("Cross bridge");
    bench.load("| Cross |\n| --- |\n| brdge |\n\nGo");
    bench.click("Next control");
    let word = bench.text_bounds(|drawn| drawn == "brdge");
    let word = word.expect("the word is drawn");
    bench.right_at(point(word.left() + px(12.), word.center().y));
    bench.click("bridge");
    bench.expect_words("| Cross |\n| --- |\n| bridge |\n\nGo");
    bench.load(words);
    // No mark while the keyboard is in another place, but its menu keeps it.
    bench.click("Next control");
    assert_eq!(wavy(&mut bench), 0);
    bench.click_word("Cross");
    bench.right("Zyrrith");
    assert_eq!(wavy(&mut bench), 3, "under the menu");
    bench.press("escape");
    bench.click("Next control");
    assert_eq!(wavy(&mut bench), 0, "the menu closed");
    bench.click_word("Cross");
    bench.right("Zyrrith");
    bench.click("Add to campaign words");
    assert_eq!(wavy(&mut bench), 2);
    let file = bench.campaign().path.join(splat_content_ui::spelling::FILE);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Zyrrith\n");
    // A correction at the caret, in prose and in a cell.
    let at = bench.of("brdge") + 2;
    bench.select(at..at, false);
    bench.press("shift-f10");
    bench.capture("note-spelling__01-menu__1200x800");
    bench.click("bridge");
    let fixed = words.replacen("brdge", "bridge", 1);
    bench.expect_words(&fixed);
    let cell = bench.cell_at("brdge");
    bench.click_at(cell);
    bench.press("shift-f10");
    bench.expect_unclipped("Insert row above");
    bench.click("bridge");
    bench.expect_words(&words.replace("brdge", "bridge"));
    assert_eq!(wavy(&mut bench), 0);
    // The menu reads its word after the composed letters land.
    for (keys, fixed) in [("", "あかAt\n\nbridge"), ("shift-f10", "あかAt\n\nbrdge")] {
        bench.set("‸At\n\nbrdge");
        bench.compose("あか");
        match keys {
            "" => bench.right("brdge"),
            keys => bench.press(keys),
        }
        bench.expect_unclipped("Select all");
        if keys.is_empty() {
            bench.click("bridge");
        }
        bench.expect_no_target("bridge", "the caret is on another word");
        bench.press("escape");
        bench.expect_words(fixed);
    }
    bench.load(&words.replace("brdge", "bridge"));
    // Undo of the added word leaves the corrections; Ctrl+Z leaves the word.
    bench.click("Undo add “Zyrrith”");
    assert!(!file.exists());
    bench.click_word("Cross");
    assert_eq!(wavy(&mut bench), 1);
    bench.expect_words(&words.replace("brdge", "bridge"));
}

// What the tests of a page do with its note editor.

/// The byte of the note nearest to `at` on its row.
pub(crate) fn stop_under(shell: &mut Shell, note: &NoteHandle, at: Point<Pixels>) -> usize {
    let read = shell.inspect(|cx| note.read(cx).words);
    let half = Type::Prose.line_px() / 2.;
    let stops = (0..=read.len()).filter(|byte| read.is_char_boundary(*byte));
    let on_row = stops.filter_map(|byte| {
        let place = place(shell, note, byte)?;
        ((place.y - at.y).abs() <= half).then(|| (byte, f32::from((place.x - at.x).abs())))
    });
    let nearest = on_row.min_by(|a, b| a.1.total_cmp(&b.1));
    nearest.expect("a letter on the row").0
}

/// A note with each part that a page can hold. `note_art` gives its picture.
pub(crate) const PAGE: &str = "A walled town on the salt road, half a day from the coast. Its people sell lamp oil and keep the last lighthouse that still burns, and nobody in the town will say who pays for the oil.

## Rooms

The gatehouse, the hall and the cellar stand round one yard. [[Lady Isaura Venn]] holds the keys to all three.

### Gate

Two guards stand watch at night. They let in who they know, and they know **everyone** by the sound of a boot on the stones.

- Ask for the captain by name
- Pay the toll of two silver
  - Or show a pilgrim's badge
- [ ] The gate closes at the ninth bell, and it does not open again before the first light of the day

### Hall

> [!read-aloud] The hall at dusk
> Cold air rolls out of the dark, and a bell answers from far below.

> [!warning] Loose stones
> A step on the third stone rings the bell.

> [!secret] The cellar door
> The key is under the third stone.

*The harbour* ([image](https://a/watchtower.png))

The harbour wall was built twice.

## Prices

| Ware | Price | Seller | Where to ask | What the seller wants |
| --- | --- | --- | --- | --- |
| Lamp oil | 2 sp | Orrin | At the long table by the door | News from the coast road |
| Salt fish | 4 cp | Maud | On the quay, before noon | A quiet word with the harbour watch |

> The sea gives back what it is owed.

```
Watch bell: 3, 6, 9
```

# After the fire

The town stands again.
";

/// The picture of `PAGE`, while the folder lives.
pub(crate) fn note_art(shell: &mut Shell, width: u32, height: u32) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("a folder");
    std::fs::create_dir(root.path().join("Figures")).expect("the figures folder");
    let shade = |x: u32, y: u32| ((x * 160 / width) as u8, (y * 160 / height) as u8);
    let map = image::RgbImage::from_fn(width, height, |x, y| {
        let (across, down) = shade(x, y);
        image::Rgb([40 + across / 2, 60 + down / 2, 120 - down / 2])
    });
    map.save(root.path().join("Figures/map.png"))
        .expect("the image");
    let file = root.path().join(splat::content::art::ART_FILE);
    let links = "```json\n{\"splat_art\":1,\"links\":{\"https://a/watchtower.png\":\"Figures/map.png\"}}\n```\n";
    std::fs::write(file, links).expect("the art file");
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update_and_notify(|root| crate::art::use_index(&root.ctx, index));
    root
}
