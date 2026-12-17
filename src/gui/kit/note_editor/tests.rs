//! The note editor against the plain source editor, on one invented note with every kind of
//! block.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::{EditAnswer, NoteEditor, NoteHandle, SET_VALUES};
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Query, Shell};
use crate::gui::kit::v_flex;
use crate::gui::kit::{EditorHandle, TextEditor};
use crate::gui::theme::Type;
use crate::gui::theme::TypeFace;
use gpui::MouseButton::{Left, Right};
use gpui::{
    App, Entity, EntityInputHandler as _, FocusHandle, Focusable as _, IntoElement, ParentElement,
    Styled, Window, div, px,
};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::history::{Snapshot, Versions};
use splat_content_ui::note_editor::{BlockKind, segments, segments_with};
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

/// A block quote that holds a paragraph, a blank `>` line, a list of two items (one with a
/// nested item), another blank `>` line and a paragraph; then a callout with lines under it.
/// A blank `>` line is a blank run of its own, drawn as a line of space in the quote.
const QUOTE_NOTE: &str = "Before the quote.

> The ferry waits.
>
> - Rope
>   - Tar
> - Oars
>
> After the list.

> [!note] Tolls
> Two silver a head.
> Half for a child.

After the callout.
";

const QUOTE_CASES: [&str; 6] = [
    "Alder\n\n```\n>\n```\n\nFir",
    "| Ford | Reed |\n| --- | --- |\n| > | Elm |",
    "<div>\n>\n</div>\n\nAsh",
    "> > Ash\n> >\n> > Fir",
    "> [!note] Ford\n> Reed\n>\n> Ash",
    "- Alder\n      >\n  reed\n- Fir",
];

thread_local! {
    /// The note editor's width in `show` (the wrap sweep changes it).
    static NOTE_WIDTH: Cell<f32> = const { Cell::new(520.0) };
    /// The note editor's height in `show` (a capture of a whole note sets it).
    static NOTE_HEIGHT: Cell<f32> = const { Cell::new(560.0) };
    /// The plain editor's width in `show`: `match_plain_wrap` sets it so that both wrap alike.
    static PLAIN_WIDTH: Cell<f32> = const { Cell::new(520.0) };
    /// The blocks the note editor in `show` manages (`NoteEditor::managed`).
    static MANAGED: Cell<Option<splat_content_ui::note_editor::Managed>> = const { Cell::new(None) };
    /// The notes the note editor in `show` links (`NoteEditor::new`).
    static LINKS: RefCell<Rc<TestLinks>> = RefCell::new(Rc::new(TestLinks::of(&[])));
}

/// Notes by name and path, as the link picker reads them: invented, in a list (a test's own
/// index); the rows asked are counted (`ROWS_ASKED`).
struct TestLinks {
    notes: Vec<(uuid::Uuid, String, String)>,
    /// The notes made and not taken back: a test takes one out to stand for a file changed
    /// since (its Undo then refuses).
    created: Rc<RefCell<Vec<String>>>,
}

impl TestLinks {
    fn of(notes: &[(&str, &str)]) -> Self {
        Self {
            notes: notes
                .iter()
                .enumerate()
                .map(|(at, (name, path))| {
                    (
                        uuid::Uuid::from_u128(at as u128 + 1),
                        (*name).to_owned(),
                        (*path).to_owned(),
                    )
                })
                .collect(),
            created: Rc::default(),
        }
    }
}

impl super::LinkSource for TestLinks {
    fn has_section(&self, _: &super::NoteKey, heading: &str) -> bool {
        heading == "Road"
    }

    fn check_host(
        &self,
        _: super::BodyRevision,
        _: &str,
        _: &gpui::App,
    ) -> Result<(), crate::world::UnmakeError> {
        Ok(())
    }

    fn revision(&self) -> u64 {
        self.notes.len() as u64
    }

    fn loading(&self) -> bool {
        false
    }

    fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize) {
        let typed = splat_content::matching::Typed::new(words);
        let found: Vec<usize> = (0..self.notes.len())
            .filter(|&at| typed.name(&self.notes[at].1.to_lowercase()).is_some())
            .collect();
        let all = found.len();
        (found.into_iter().take(best).collect(), all)
    }

    fn lower_name(&self, at: usize) -> Option<String> {
        Some(self.notes.get(at)?.1.to_lowercase())
    }

    fn row(&self, at: usize) -> Option<crate::gui::kit::PickerRow<super::NoteKey>> {
        let (id, name, path) = self.notes.get(at)?;
        Some(crate::gui::kit::PickerRow {
            key: super::NoteKey::File {
                id: *id,
                path: path.clone().into(),
            },
            words: name.clone().into(),
            detail: Some(crate::gui::kit::picker::Detail::Path(path.clone().into())),
        })
    }

    fn place(&self, key: &super::NoteKey) -> Option<usize> {
        let super::NoteKey::File {
            id: key,
            path: file,
        } = key
        else {
            return None;
        };
        self.notes
            .iter()
            .position(|(id, _, path)| id == key && path == &**file)
    }

    fn link(
        &self,
        key: &super::NoteKey,
        shown: Option<&str>,
        context: splat_content_ui::note_editor::LinkContext,
    ) -> Result<super::NoteLink, String> {
        let at = self
            .place(key)
            .ok_or("That note is gone from the campaign.")?;
        let (_, name, path) = &self.notes[at];
        let target = path.trim_end_matches(".md");
        let bar = match context {
            splat_content_ui::note_editor::LinkContext::Prose => "|",
            splat_content_ui::note_editor::LinkContext::Table => "\\|",
        };
        Ok(super::NoteLink::Vault(format!(
            "[[{target}{bar}{}]]",
            shown.unwrap_or(name)
        )))
    }

    fn entry_link(
        &self,
        entry: &crate::lookup::EntryFile,
        shown: Option<&str>,
        context: splat_content_ui::note_editor::LinkContext,
    ) -> Result<super::NoteLink, String> {
        let key = super::NoteKey::File {
            id: entry.id,
            path: entry.path.clone().into(),
        };
        self.link(&key, shown, context)
    }

    fn plan(
        &self,
        made: super::Made,
        _: splat_content_ui::note_editor::LinkContext,
        _: &mut gpui::App,
    ) -> Result<super::NewNote, String> {
        match made {
            super::Made::Note { name, shown } => Ok(super::NewNote {
                link: match &shown {
                    Some(label) if label != &name => format!("[[{name}|{label}]]"),
                    _ => format!("[[{name}]]"),
                },
                made: super::Made::Note { name, shown },
            }),
            super::Made::Npc(_) | super::Made::Entry { .. } => {
                Err("No World in a test.".to_owned())
            }
        }
    }

    fn make(&self, new: &super::NewNote, _: &mut gpui::App) -> Result<super::MadeFile, String> {
        let super::Made::Note { name, .. } = &new.made else {
            return Err("No World in a test.".to_owned());
        };
        if self.created.borrow().contains(name) {
            return Err("The file appeared before Create.".to_owned());
        }
        Ok(self.made(name, super::MadeKind::Note))
    }

    /// A pasted image is `Pasted image.png` (its kind from its bytes, as the app reads it), a
    /// dropped file keeps its name; both are saved in `Art`. Another kind is refused with the
    /// app's words.
    fn attach(
        &self,
        _: &std::path::Path,
        image: super::NewImage,
        _: &mut gpui::App,
    ) -> Result<super::Attached, String> {
        let name = match image {
            super::NewImage::Pasted { bytes } => {
                format!("Pasted image.{}", crate::world::attach::pasted(&bytes)?)
            }
            super::NewImage::File(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let made = self.made(
            &name,
            super::MadeKind::Image {
                folder: "Art".to_owned(),
                path: std::env::temp_dir().join("Art").join(&name),
            },
        );
        Ok(super::Attached {
            embed: format!("![[{name}]]"),
            made: Some(made),
        })
    }

    fn npc_destination(&self, _: &str) -> Result<String, String> {
        Err("No tables in a test.".to_owned())
    }

    fn npc_tables(&self) -> Result<splat_content_ui::npc_generator::Tables, String> {
        Err("No tables in a test.".to_owned())
    }
}

impl TestLinks {
    /// A file made: kept in `created` until its Undo takes it out.
    fn made(&self, name: &str, kind: super::MadeKind) -> super::MadeFile {
        let name = name.to_owned();
        self.created.borrow_mut().push(name.clone());
        let (created, made) = (self.created.clone(), name.clone());
        super::MadeFile {
            name,
            kind,
            unmake: Rc::new(move |_| {
                let mut created = created.borrow_mut();
                let at = created
                    .iter()
                    .position(|other| *other == made)
                    .ok_or_else(|| {
                        crate::world::UnmakeError::Ended(format!(
                            "“{made}” changed or moved since Splat made it, so it stays."
                        ))
                    })?;
                created.remove(at);
                Ok(None)
            }),
        }
    }
}

/// The managed blocks of the checks: a Splat data call-out and a Splat comment.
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

/// A note with no markup: paragraphs, short and long rows, blank runs, a paragraph that wraps,
/// letters of several bytes. Drawn, each block looks as its source does, so Up and Down agree
/// with the plain editor's.
const PLAIN_NOTE: &str = "Birch grove at dawn.
A short row.

The long paragraph keeps going so that it wraps over several rows in the editor, past the mill and the old tower and the three stones by the river ford.
Tiny

Ünïcödé words and 漢字 here, then more.



Last line of the night.
";

/// The two forms of `words`: as written, and with no last newline. (A file with `\r\n` reaches
/// the note as `\n`: the session page's `a_crlf_note_reads_as_its_twin_and_saves_with_lf`.)
fn forms_of(words: &str) -> [String; 2] {
    [words.to_owned(), words.trim_end_matches('\n').to_owned()]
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
    let line = Type::Prose.line_px();
    let away = if segment.start == 0 { words.len() } else { 0 };
    let close = |shell: &mut Shell| {
        shell.update(|_, window, cx| note.set_caret(away, window, cx));
    };
    close(shell);
    let bounds = shell
        .text_bounds(|drawn| drawn.starts_with(mark))
        .ok_or_else(|| format!("{mark:?} is not drawn"))?;
    let lines = (f32::from(bounds.size.height) / f32::from(line)).round() as usize;
    let mut drawn = Vec::new();
    for row in 0..lines {
        close(shell);
        shell.click_at(gpui::point(
            bounds.left() + px(1.0),
            bounds.top() + line * (row as f32 + 0.5),
        ));
        drawn.push(shell.inspect(|cx| note.caret(cx)));
    }
    let start = segment.start;
    shell.update(|_, window, cx| note.set_caret(start, window, cx));
    let tops: Vec<(usize, f32)> = shell.inspect(|cx| {
        segment
            .clone()
            .filter(|at| words.is_char_boundary(*at))
            .filter_map(|at| Some((at, f32::from(note.bounds_at(at, cx)?.top()))))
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

/// The two forms of the fixture: as written, and with no last newline.
fn forms() -> [String; 2] {
    forms_of(NOTE)
}

/// A test's draft of the note: it owns the words, their revision and their one typing history,
/// as the page's draft does (`NoteBody`), and answers the editor's `on_edit` and `on_step`.
#[derive(Default)]
pub(crate) struct TestDraft {
    pub words: String,
    pub versions: Versions,
}

impl TestDraft {
    pub fn snapshot(&self) -> Snapshot {
        self.versions.snapshot(&self.words)
    }
}

/// The note editor and the plain source editor, side by side. The note's words are its draft's
/// (`draft`, mirrored in `note_words` after each write); the plain editor's are the words its
/// `on_change` last gave.
struct Pair {
    /// Only this editor needs painting during an isolated comparison pass.
    only: Rc<Cell<Option<Which>>>,
    note: NoteHandle,
    plain: EditorHandle,
    draft: Rc<RefCell<TestDraft>>,
    note_words: Rc<RefCell<String>>,
    plain_words: Rc<RefCell<String>>,
    /// How many of the DM's edits the draft took.
    changes: Rc<Cell<usize>>,
}

/// Where each display row of `text`, the words `input` holds, starts.
fn row_starts(input: &gpui_component::input::TextareaState, text: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut last = None;
    for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
        let top = input.range_to_bounds(&(at..at)).map(|caret| caret.top());
        if top != last {
            starts.push(at);
            last = top;
        }
    }
    starts
}

/// The editor comparisons exercise two real controls at their usual positions.
/// They use neither the rail nor a screenshot of the whole app.
fn editor_shell(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Empty);
    shell.update(|root, _, _| root.pages.reader.isolated = true);
    shell
}

fn show(shell: &mut Shell, words: &str) -> Pair {
    show_with_plain_type(shell, words, Type::Prose)
}

/// Compare the keys that move through the Markdown itself with a plain text area.
fn show_source(shell: &mut Shell, words: &str) -> Pair {
    let pair = show(shell, words);
    shell.update(|_, window, cx| pair.note.toggle_source(window, cx));
    assert!(shell.inspect(|cx| pair.note.is_source(cx)));
    pair
}

/// A note-only walk or layout check never moves the keyboard into the plain editor.
fn show_note(shell: &mut Shell, words: &str) -> Pair {
    let pair = show(shell, words);
    pair.only.set(Some(Which::Note));
    pair
}

fn show_with_plain_type(shell: &mut Shell, words: &str, ty: Type) -> Pair {
    let kept: Rc<RefCell<Option<(NoteHandle, EditorHandle)>>> = Rc::default();
    let only = Rc::new(Cell::new(None));
    let draw_only = only.clone();
    let draft = Rc::new(RefCell::new(TestDraft::default()));
    {
        let mut draft = draft.borrow_mut();
        let TestDraft {
            words: held,
            versions,
        } = &mut *draft;
        versions.reset(held, words);
    }
    let note_words = Rc::new(RefCell::new(words.to_owned()));
    let plain_words = Rc::new(RefCell::new(words.to_owned()));
    let changes = Rc::new(Cell::new(0));
    let (draw_kept, draw_draft, draw_note, draw_plain, draw_changes) = (
        kept.clone(),
        draft.clone(),
        note_words.clone(),
        plain_words.clone(),
        changes.clone(),
    );
    shell.update(move |root, _, cx| {
        let (kept, draft, note_words, plain_words, changes) = (
            draw_kept.clone(),
            draw_draft.clone(),
            draw_note.clone(),
            draw_plain.clone(),
            draw_changes.clone(),
        );
        let only = draw_only.clone();
        root.pages.reader.preview = Some(Rc::new(move |root, window, cx| {
            let only = if root.pages.reader.isolated {
                only.get()
            } else {
                None
            };
            let (note, plain) = kept
                .borrow_mut()
                .get_or_insert_with(|| {
                    (
                        NoteHandle::new("", window, cx),
                        EditorHandle::new("", window, cx),
                    )
                })
                .clone();
            // Keep both slots so the wrap widths and every gesture's coordinates stay the same.
            let draw_note = only != Some(Which::Plain) || note.focused(window, cx);
            let draw_plain = only != Some(Which::Note) || plain.focused(window, cx);
            v_flex()
                .gap(px(16.0))
                .child(
                    div()
                        .w(px(NOTE_WIDTH.get()))
                        .h(px(NOTE_HEIGHT.get()))
                        .children(draw_note.then(|| {
                            let counted = changes.clone();
                            let (edits, steps) = (draft.clone(), draft.clone());
                            let (edited_words, stepped_words) =
                                (note_words.clone(), note_words.clone());
                            let snapshot = draft.borrow().snapshot();
                            {
                                let links: super::NoteLinks =
                                    LINKS.with(|links| links.borrow().clone());
                                let editor = NoteEditor::new("note-editor", snapshot, links)
                                    .file(std::path::Path::new("Notes/Note.md"));
                                match MANAGED.with(Cell::get) {
                                    Some(managed) => editor.managed(managed),
                                    None => editor,
                                }
                            }
                            .handle(&note)
                            .name("Note editor")
                            .fill()
                            .on_edit(move |edit, base, _, _| {
                                let mut draft = edits.borrow_mut();
                                let TestDraft { words, versions } = &mut *draft;
                                let applied = Some(versions.edit(words, base, edit));
                                counted.set(counted.get() + 1);
                                words.clone_into(&mut edited_words.borrow_mut());
                                Some(EditAnswer {
                                    applied,
                                    now: draft.snapshot(),
                                })
                            })
                            .on_step(move |back, _, _| {
                                let mut draft = steps.borrow_mut();
                                let TestDraft { words, versions } = &mut *draft;
                                let stepped = versions.step(words, back);
                                words.clone_into(&mut stepped_words.borrow_mut());
                                stepped.map(|_| draft.snapshot())
                            })
                        })),
                )
                .child(
                    // Tall enough to lay out every row of `PLAIN_NOTE`: the text area places an
                    // Up or Down into a row it has not laid out by its column, not its x.
                    div()
                        .w(px(PLAIN_WIDTH.get()))
                        .h(px(600.0))
                        .children(draw_plain.then(|| {
                            let typed_plain = plain_words.clone();
                            TextEditor::new("plain-editor", plain_words.borrow().clone())
                                .handle(&plain)
                                .name("Plain editor")
                                .markdown_source()
                                .text_type(ty)
                                .fill()
                                .on_change(move |now: &str, _, _| {
                                    *typed_plain.borrow_mut() = now.to_owned();
                                })
                        })),
                )
                .into_any_element()
        }));
        cx.notify();
    });
    let (note, plain) = kept.borrow().clone().expect("the handles");
    Pair {
        only,
        note,
        plain,
        draft,
        note_words,
        plain_words,
        changes,
    }
}

/// Which editor a key script runs on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Which {
    Note,
    Plain,
}

impl Which {
    fn other(self) -> Self {
        match self {
            Self::Note => Self::Plain,
            Self::Plain => Self::Note,
        }
    }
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
        shell.update(|_, window, cx| self.place(which, words, selection, reversed, window, cx));
    }

    fn place(
        &self,
        which: Which,
        words: &str,
        selection: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        words.clone_into(&mut self.plain_words.borrow_mut());
        self.plain.show_other_words(words.to_owned(), window, cx);
        match which {
            Which::Note => {
                self.note
                    .select_with_direction(selection, reversed, window, cx);
                self.note.focus(window, cx);
            }
            Which::Plain => {
                self.plain.select_with_direction(selection, reversed, cx);
                self.plain.focus(window, cx);
            }
        }
    }

    fn reset_draft(&self, words: &str) -> Snapshot {
        self.write(|draft| draft.versions.reset(&mut draft.words, words))
    }

    /// Words from elsewhere in the note: the draft takes them as a load (no history), as a
    /// reload gives them, and the editor follows now.
    fn other_words(&self, shell: &mut Shell, words: &str) {
        let now = self.reset_draft(words);
        shell.update(|_, window, cx| self.note.follow(&now, window, cx));
    }

    /// A load from disk has a new load id, even when the words are the same.
    fn loaded_words(&self, shell: &mut Shell, words: &str) {
        let now = self.write(|draft| draft.versions.loaded(&mut draft.words, words));
        shell.update(|_, window, cx| self.note.follow(&now, window, cx));
    }

    fn input(&self, which: Which, cx: &App) -> Entity<TextareaState> {
        match which {
            Which::Note => self.note.input(cx),
            Which::Plain => self.plain.input(),
        }
    }

    /// Run the same scenario from a fresh start in each editor, in the given order.
    fn replay<T>(
        &self,
        shell: &mut Shell,
        first: Which,
        words: &str,
        start: Range<usize>,
        mut run: impl FnMut(&mut Shell, Which) -> T,
    ) -> [T; 2] {
        let isolated = shell.read(|root| root.pages.reader.isolated);
        let results = [first, first.other()].map(|which| {
            if isolated {
                // A replay starts after both controls have their words and the chosen
                // one has focus. No gesture sees the previous selection on the new words.
                self.only.set(Some(which));
                let now = self.reset_draft(words);
                shell.update(|_, window, cx| {
                    self.note.follow(&now, window, cx);
                    self.place(which, words, start.clone(), false, window, cx);
                });
            } else {
                self.reset(shell, which, words, start.clone(), false);
            }
            run(shell, which)
        });
        self.only.set(None);
        results
    }

    /// The app's own write of the whole note, with the caret it leaves: one step of the draft's
    /// history; the editor follows at once.
    fn own(&self, shell: &mut Shell, words: &str, caret: usize) {
        let now = self.write(|draft| {
            let TestDraft {
                words: held,
                versions,
            } = draft;
            versions.own(held, words, Some((caret..caret, false)));
        });
        shell.update(|_, window, cx| self.note.follow(&now, window, cx));
    }

    /// A write of the draft's, and its snapshot after it (`note_words` follows).
    fn write(&self, write: impl FnOnce(&mut TestDraft)) -> Snapshot {
        let mut draft = self.draft.borrow_mut();
        write(&mut draft);
        draft.words.clone_into(&mut self.note_words.borrow_mut());
        draft.snapshot()
    }

    /// The plain editor's width, set so that its text area's bounds (where it wraps) are the
    /// open block's (the two text areas' paddings differ), each measured while it has the
    /// keyboard (a frame's width can change with the keyboard).
    fn match_plain_wrap(&self, shell: &mut Shell) {
        let long = PLAIN_NOTE.find("past the mill").unwrap();
        let width = |shell: &mut Shell, which: Which| {
            self.reset(shell, which, PLAIN_NOTE, long..long, false);
            shell.inspect(|cx| {
                let input = self.input(which, cx);
                f32::from(input.read(cx).input_bounds().size.width)
            })
        };
        for _ in 0..4 {
            let (note, plain) = (width(shell, Which::Note), width(shell, Which::Plain));
            if (note - plain).abs() < 0.001 {
                return;
            }
            PLAIN_WIDTH.with(|width| width.set(width.get() + note - plain));
            shell.update(|_, window, _| window.refresh());
        }
        let (note, plain) = (width(shell, Which::Note), width(shell, Which::Plain));
        assert!(
            (note - plain).abs() < 0.001,
            "the plain editor wraps where the note does: {note} and {plain}"
        );
    }

    /// The words and the selection (bytes of the whole note, the caret's side) of `which`.
    fn state(&self, shell: &mut Shell, which: Which) -> (String, Range<usize>, bool) {
        shell.inspect(|cx| match which {
            Which::Note => {
                let read = self.note.read(cx);
                (read.words.to_string(), read.selection, read.reversed)
            }
            Which::Plain => {
                let (range, reversed) = self.plain.selected(cx);
                (self.plain.words(cx).to_string(), range, reversed)
            }
        })
    }

    fn note_text(&self, shell: &mut Shell) -> String {
        shell.inspect(|cx| self.note.read(cx).words.to_string())
    }

    fn note_selection(&self, shell: &mut Shell) -> Range<usize> {
        shell.inspect(|cx| self.note.read(cx).selection)
    }

    /// Reset both editors and give the note the keyboard at a single caret.
    fn reset_note_at(&self, shell: &mut Shell, words: &str, caret: usize) {
        self.reset(shell, Which::Note, words, caret..caret, false);
    }

    /// The note editor's words agree everywhere: the text area with the model, the caller's copy
    /// with the model, and the seat is the one the selection derives.
    fn consistent(&self, shell: &mut Shell, what: impl std::fmt::Display) {
        let (source, seat, derived, live) = shell.inspect(|cx| {
            let model = self.note.model(cx, |model| {
                (
                    model.source().to_owned(),
                    model.seat(),
                    model.selection().map(|selection| {
                        let block = splat_content_ui::note_editor::seat(model.source(), selection);
                        if let Some(cell) = model.active_cell() {
                            let table = model.table_at(block.start().get()).expect("cell in table");
                            let words = table.words(cell).expect("explicit cell");
                            assert!(
                                words.start <= selection.range().start
                                    && selection.range().end <= words.end
                            );
                            let mut fresh =
                                splat_content_ui::note_editor::NoteModel::new(model.source());
                            fresh.set_selection(selection);
                            fresh.resume_cell();
                            fresh.seat().expect("seat for the selected cell")
                        } else {
                            block
                        }
                    }),
                )
            });
            // The whole note with the text area's words in the seat's place.
            let text = self.note.input(cx).read(cx).value().to_string();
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

    /// The open block's source, including any marks the text area hides.
    fn open_text(&self, shell: &mut Shell) -> String {
        shell.inspect(|cx| {
            self.note
                .model(cx, |model| model.view().unwrap().text.to_owned())
        })
    }

    /// Run `keys` (with `typed` words between, as `type_text` gives them) on both editors from
    /// the same start, and compare the words and the selection after every step.
    fn same_keys(&self, shell: &mut Shell, words: &str, start: Range<usize>, steps: &[Step]) {
        let [plain, note] =
            self.replay(shell, Which::Plain, words, start.clone(), |shell, which| {
                let mut states = Vec::new();
                for step in steps {
                    match step {
                        Step::Keys(keys) => shell.press(keys),
                        Step::Type(words) => shell.type_text(words),
                        Step::Insert(words) => shell.insert_text(words),
                    }
                    states.push(self.state(shell, which));
                    if which == Which::Note {
                        self.consistent(shell, format_args!("{step:?} from {start:?}"));
                    }
                }
                states
            });
        let carets = |states: &[State]| {
            states
                .iter()
                .map(|state| state.1.clone())
                .collect::<Vec<_>>()
        };
        for (n, (plain_state, note_state)) in plain.iter().zip(&note).enumerate() {
            assert_eq!(
                note_state,
                plain_state,
                "after {:?} (step {n}) from {start:?}: the note editor and the plain editor agree (note {:?}, plain {:?})",
                steps[n],
                carets(&note),
                carets(&plain)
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

/// Send moves and then type through the same text area in one update.
fn move_then_type(
    input: &Entity<TextareaState>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
    moves: impl FnOnce(&FocusHandle, &mut Window, &mut App),
) {
    let focus = input.read(cx).focus_handle(cx);
    moves(&focus, window, cx);
    input.update(cx, |input, cx| {
        input.replace_text_in_range(None, text, window, cx)
    });
}

/// Opening a paragraph leaves its words in place. The same selection can be edited
/// in either view, and the draft always receives Markdown.
#[test]
fn formatted_words_stay_in_place_while_editing() {
    let mut shell = Shell::new("gpui-note-editor-seat", Seed::Empty);
    let original = "See **Mara** and glow at [ford](gate.md).\n\nAfter.";
    let pair = show(&mut shell, original);
    let shown =
        |shell: &mut Shell| shell.inspect(|cx| pair.note.input(cx).read(cx).value().to_string());
    let middle = original.find("Mara").unwrap() + 2;
    let start = shell.inspect(|cx| pair.note.drawn_point(middle, cx).unwrap());
    let below = drawn(&mut shell, "After.").top();
    let row = drawn(&mut shell, "See ");
    shell.click_at(gpui::point(start.x + px(0.5), row.center().y));
    assert_eq!(
        shown(&mut shell),
        "See Mara and glow at ford.",
        "the active paragraph keeps its formatting"
    );
    assert_eq!(pair.note_selection(&mut shell), middle..middle);
    let caret = shell.inspect(|cx| pair.note.caret_bounds(cx).unwrap());
    assert!(
        (caret.left() - start.x).abs() <= px(1.),
        "the clicked word moved"
    );
    assert_eq!(drawn(&mut shell, "After.").top(), below);
    assert_eq!(pair.changes.get(), 0);
    shell.inspect(|cx| {
        let input = pair.note.input(cx);
        let styles = input.read(cx).decorations();
        assert!(
            styles
                .iter()
                .any(|d| d.range == (4..8)
                    && d.style.font_weight == Some(Type::ProseStrong.weight())),
            "Mara stays bold"
        );
    });
    shell.press("shift-right");
    assert_eq!(pair.note_selection(&mut shell), middle..middle + 1);
    shell.type_text("y");
    let typed = original.replace("Mara", "Maya");
    assert_eq!(*pair.note_words.borrow(), typed);
    assert_eq!(shown(&mut shell), "See Maya and glow at ford.");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), original);
    shell.press("ctrl-shift-z");
    assert_eq!(pair.note_text(&mut shell), typed);

    let label = typed.find("ford").unwrap();
    shell.update(|_, window, cx| {
        pair.note
            .select_with_direction(label..label + 4, true, window, cx);
    });
    let before = (typed.clone(), label..label + 4, true);
    let changes = pair.changes.get();
    shell.press("ctrl-e");
    assert_eq!(shown(&mut shell), typed.lines().next().unwrap());
    assert_eq!(pair.state(&mut shell, Which::Note), before);
    shell.press("ctrl-e");
    assert_eq!(shown(&mut shell), "See Maya and glow at ford.");
    assert_eq!(pair.state(&mut shell, Which::Note), before);
    assert_eq!(pair.changes.get(), changes, "changing view is not an edit");
    shell.update(|_, window, cx| pair.note.compose("わ", window, cx));
    assert_eq!(
        *pair.note_words.borrow(),
        typed,
        "the composition is still open"
    );
    shell.update(|_, window, cx| pair.note.commit("渡", window, cx));
    assert_eq!(*pair.note_words.borrow(), typed.replace("ford", "渡"));
    assert_eq!(shown(&mut shell), "See Maya and glow at 渡.");
    shell.press("ctrl-z");
    assert_eq!(pair.state(&mut shell, Which::Note), before);

    // Replace part of the bold word, the space after it and plain text as one edit.
    pair.note.set_caret_now(&mut shell, middle);
    for _ in "ya and g".chars() {
        shell.press("shift-right");
    }
    shell.press("ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("ya and g"));
    shell.type_text("y");
    assert_eq!(
        *pair.note_words.borrow(),
        "See **Ma**ylow at [ford](gate.md).\n\nAfter."
    );
    assert_eq!(shown(&mut shell), "See Maylow at ford.");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), typed);

    // Selecting every visible letter does not authorize deletion of hidden words.
    let secret = "M%%secret%%ara";
    pair.reset_note_at(&mut shell, secret, 0);
    shell.press("shift-end");
    shell.type_text("X");
    assert_eq!(shown(&mut shell), "X");
    assert_eq!(*pair.note_words.borrow(), "%%secret%%X");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), secret);

    let list = "- M%%secret%%ara";
    pair.reset_note_at(&mut shell, list, 2);
    shell.press("shift-end enter");
    let changed = pair.note_text(&mut shell);
    assert!(
        changed.contains("%%secret%%"),
        "Enter lost a hidden comment: {changed:?}"
    );
    assert!(!changed.contains("ara") && changed.contains('\n'));
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), list);

    let marked = "See [Gate](gate.md) and **Mara**";
    pair.reset_note_at(&mut shell, marked, 0);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("See Gate and Mara"));
    shell.press("ctrl-v");
    assert_eq!(
        pair.note_text(&mut shell),
        marked,
        "pasting the same words keeps the link"
    );

    for (link, definition) in [
        ("[Gate](east.md)", ""),
        ("[Gate][east]", "\n\n[east]: east.md"),
    ] {
        let gates = format!("See {link} then [Gate](west.md).{definition}");
        let east = gates.find("Gate").unwrap();
        let west = gates.rfind("Gate").unwrap();
        pair.reset(&mut shell, Which::Note, &gates, east..east + 4, false);
        shell.press("ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some("Gate"));
        pair.reset(&mut shell, Which::Note, &gates, west..west + 4, true);
        shell.press("ctrl-v");
        assert_eq!(
            pair.note_text(&mut shell),
            gates.replace("[Gate](west.md)", link)
        );
        shell.press("ctrl-z");
        assert_eq!(pair.note_text(&mut shell), gates);
        pair.reset(&mut shell, Which::Note, &gates, west..west + 4, true);
        shell.press("ctrl-shift-v");
        assert_eq!(
            pair.note_text(&mut shell),
            gates,
            "plain paste keeps the target"
        );
    }

    let at = marked.find("Gate").unwrap();
    pair.reset(&mut shell, Which::Note, marked, at..at + 4, false);
    shell.type_text("East");
    shell.press("space");
    shell.type_text("Gate");
    assert_eq!(
        pair.note_text(&mut shell),
        "See [East Gate](gate.md) and **Mara**"
    );

    let moved = "Meet [[Hobb]] at the [ford](gate.md), **armed**";
    let note = format!("{moved}\n\nLater: ");
    pair.reset(&mut shell, Which::Note, &note, 0..moved.len(), false);
    shell.press("ctrl-x");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some(moved),
        "Cut carries the Markdown"
    );
    assert_eq!(pair.note_text(&mut shell), "\n\nLater: ");
    shell.press("ctrl-end ctrl-v");
    assert_eq!(pair.note_text(&mut shell), format!("\n\nLater: {moved}"));
    shell.press("ctrl-z ctrl-z");
    assert_eq!(pair.note_text(&mut shell), note);
    pair.reset(&mut shell, Which::Note, &note, 0..moved.len(), false);
    shell.press("ctrl-c ctrl-end ctrl-v");
    assert_eq!(
        pair.note_text(&mut shell),
        format!("{note}{moved}"),
        "Copy keeps link targets in a note"
    );

    // From the open paragraph into part of a drawn label. Source and Formatted
    // must agree on the selection, including the two hidden bold marks.
    let cross = "Keep **bold** here.\n\nSee [Gate](east.md) and *rest*.";
    let end = cross.find("Gate").unwrap() + 2;
    pair.reset_note_at(&mut shell, cross, 3);
    let (start, stop) = shell.inspect(|cx| {
        let start = pair.note.caret_bounds(cx).unwrap().center();
        let mut stop = pair.note.drawn_point(end, cx).unwrap();
        stop.y += Type::Prose.line_px() / 2.;
        (start, stop)
    });
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    for (step, point) in [(Down, start), (Move, stop), (Up, stop)] {
        shell.mouse(step, point, gpui::Modifiers::default());
    }
    shell.press("ctrl-e ctrl-e");
    let selected = pair.note_selection(&mut shell);
    shell.press("ctrl-x");
    let cut = pair.note_text(&mut shell);
    shell.press("ctrl-end ctrl-v");
    let pasted = pair.note_text(&mut shell);
    shell.press("ctrl-z ctrl-z");
    let restored = pair.note_text(&mut shell);
    pair.loaded_words(&mut shell, &restored);
    assert_eq!(
        (
            selected,
            cut.as_str(),
            pasted.as_str(),
            pair.note_text(&mut shell).as_str()
        ),
        (
            3..end,
            "Kee[te](east.md) and *rest*.",
            "Kee[te](east.md) and *rest*.p **bold** here.\n\nSee Ga",
            cross
        ),
        "a partial drag keeps the target and moves only the selected words and marks"
    );

    // The very next input after a closing mark uses the new caret position.
    pair.reset_note_at(&mut shell, "At ", 3);
    shell.type_then_press_unsettled("**dawn**!", "left");
    assert_eq!(shown(&mut shell), "At dawn!");
    assert_eq!(*pair.note_words.borrow(), "At **dawn**!");
    shell.type_text(" again");
    assert_eq!(*pair.note_words.borrow(), "At **dawn** again!");

    // A style at a caret is local to this editor. No typing means no edit for the draft.
    pair.reset_note_at(&mut shell, "", 0);
    let changes = pair.changes.get();
    shell.press("ctrl-b");
    assert_eq!(pair.note_text(&mut shell), "");
    shell.update(|_, window, cx| pair.plain.focus(window, cx));
    shell.update(|_, window, cx| pair.note.focus(window, cx));
    assert_eq!(pair.changes.get(), changes);
    shell.type_text("Plain");
    assert_eq!(pair.note_text(&mut shell), "Plain");
    for cancel in ["ctrl-b", "left right", "escape", "ctrl-z", "ctrl-e ctrl-e"] {
        pair.reset_note_at(&mut shell, "At ", 3);
        shell.press("ctrl-b");
        shell.press(cancel);
        shell.type_text("X");
        assert_eq!(pair.note_text(&mut shell), "At X", "{cancel}");
    }
    pair.reset_note_at(&mut shell, "", 0);
    shell.press("ctrl-b");
    shell.type_text("M");
    shell.type_text("ara");
    assert_eq!(shown(&mut shell), "Mara");
    assert_eq!(pair.note_text(&mut shell), "**Mara**");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), "");
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(" Ferry ".into()));
    });
    shell.press("ctrl-b ctrl-i ctrl-v");
    assert_eq!(pair.note_text(&mut shell), " ***Ferry*** ");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), "");
    shell.press("ctrl-i");
    shell.update(|_, window, cx| pair.note.compose("わ", window, cx));
    assert_eq!(*pair.note_words.borrow(), "");
    shell.update(|_, window, cx| pair.note.commit("渡", window, cx));
    assert_eq!(*pair.note_words.borrow(), "*渡*");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), "");

    // Source shows all marks, also in rows outside the open block.
    // Nothing opens until the first selection.
    let pair = show_source(&mut shell, NOTE);
    assert!(
        shell.inspect(|cx| pair.note.model(cx, |model| model.view().is_none())),
        "a new note is at rest"
    );
    let words = |shell: &mut Shell| -> Vec<String> { shell.visible_words().collect() };
    let drawn_left = drawn(&mut shell, "The party left").left();
    let at = NOTE.find("The party left").unwrap() + 4;
    pair.reset_note_at(&mut shell, NOTE, at);
    let (text, seat) = shell.inspect(|cx| {
        pair.note.model(cx, |model| {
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
    assert!(
        drawn.iter().any(|w| w == "## Tonight"),
        "Source includes the heading"
    );
    pair.consistent(&mut shell, "the caret in a paragraph");
    // One document: the open paragraph's words start at the left edge where the Reader drew
    // them at rest.
    let start = NOTE.find("The party left").unwrap();
    let open_left = shell
        .inspect(|cx| pair.note.bounds_at(start, cx))
        .expect("the open paragraph")
        .left();
    assert!(
        (f32::from(open_left) - f32::from(drawn_left)).abs() <= 1.0,
        "the open words start where the drawn ones did: {open_left:?} and {drawn_left:?}"
    );
    // In a quote and a callout, the caret at each line's start and end opens exactly that
    // line's block: a blank `>` line is a blank run of its own, a list item is its own lines.
    let pair = show_source(&mut shell, QUOTE_NOTE);
    let blocks = [
        "> The ferry waits.",
        ">",
        "> - Rope",
        ">   - Tar",
        "> - Oars",
        ">",
        "> After the list.",
        "> [!note] Tolls\n> Two silver a head.\n> Half for a child.",
    ];
    let mut start = QUOTE_NOTE.find("> The ferry").unwrap();
    for block in blocks {
        assert!(
            QUOTE_NOTE[start..].starts_with(block),
            "{block:?} at {start}"
        );
        let mut line = start;
        // An item's words, where its seat starts once the caret is past its mark.
        let item_words = ["- Rope", "- Tar", "- Oars"]
            .iter()
            .find_map(|item| block.find(item).map(|at| start + at + 2));
        for words in block.split('\n') {
            for at in [line, line + words.len()] {
                pair.reset_note_at(&mut shell, QUOTE_NOTE, at);
                let (text, seat) = shell.inspect(|cx| {
                    pair.note.model(cx, |model| {
                        (
                            model.view().unwrap().text.to_owned(),
                            model.seat().unwrap().range(),
                        )
                    })
                });
                let from = item_words.filter(|words| at >= *words).unwrap_or(start);
                assert_eq!(
                    (text.as_str(), seat),
                    (
                        &QUOTE_NOTE[from..start + block.len()],
                        from..start + block.len()
                    ),
                    "the caret at {at} ({words:?}) opens its block"
                );
                pair.consistent(&mut shell, "the caret in a quote");
            }
            line += words.len() + 1;
        }
        start += block.len() + 1;
        // The blank line between the quote and the callout.
        if QUOTE_NOTE[start..].starts_with('\n') {
            start += 1;
        }
    }
    // An open item's words are styled in their place, after the mark the seat does not hold:
    // from an item's words into an empty item, the seat's text alone (`Raven\n- `) would read
    // as a heading over a rule.
    let items = "- Raven\n- ";
    pair.reset(&mut shell, Which::Note, items, 4..items.len(), false);
    let (text, rules) = shell.inspect(|cx| {
        (
            pair.note
                .model(cx, |model| model.view().unwrap().text.to_owned()),
            pair.note.rules(cx),
        )
    });
    assert_eq!(text, "Raven\n- ", "the seat starts at the item's words");
    assert!(rules.is_empty(), "no section rule in a list: {rules:?}");
}

/// At rest: the frame's focus (Tab) opens the note at byte 0 and gives the text area the
/// keyboard; a press on a drawn word opens its block at the pressed byte; a press on a task
/// box changes one byte and moves no caret.
#[test]
fn a_note_at_rest_opens_on_focus_or_a_press() {
    let mut shell = Shell::new("gpui-note-editor-rest", Seed::Campaign);
    // A8: an empty note at rest shows one muted line, which names the marks that link; a press
    // opens it at 0, and typing starts.
    let pair = show(&mut shell, "");
    let line = drawn(&mut shell, super::EMPTY_HINT);
    assert!(super::EMPTY_HINT.contains("[[") && super::EMPTY_HINT.contains(" / "));
    shell.click_at(line.center());
    shell.type_text("Hi");
    assert_eq!(pair.note_text(&mut shell), "Hi", "typing started at once");
    // A1: a press on a drawn word at rest opens its block with the caret there.
    let pair = show(&mut shell, NOTE);
    let quote = NOTE.find("> The river").unwrap();
    let word = drawn(&mut shell, "The river is high");
    shell.click_at(gpui::point(word.left() + px(30.0), word.center().y));
    let caret = pair.note_selection(&mut shell).end;
    assert!(
        (quote + 2..quote + 12).contains(&caret),
        "at rest, the caret at the pressed word: {caret}"
    );
    let pair = show(&mut shell, NOTE);
    shell.update(|_, window, cx| {
        let focus = pair.note.frame_focus(cx);
        window.focus(&focus, cx);
    });
    let (selection, text_area) = shell.read_window(|window, cx| {
        (
            pair.note.model(cx, |model| {
                model.selection().map(|selection| selection.range())
            }),
            pair.note
                .input(cx)
                .read(cx)
                .focus_handle(cx)
                .is_focused(window),
        )
    });
    assert_eq!(selection, Some(0..0), "open at 0");
    assert!(text_area, "the text area has the keyboard");
    // A press on a drawn word.
    let word = drawn(&mut shell, "The river is high");
    shell.click_at(gpui::point(word.left() + px(30.0), word.center().y));
    let (caret, open) = shell.inspect(|cx| {
        (
            pair.note.caret(cx),
            pair.note
                .model(cx, |model| model.view().unwrap().text.to_owned()),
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
    // Issue 988: a sync ticks the box, and a press lands on the frame still on screen, where
    // the box is drawn open: the press acts only on the box as it was painted, so it does
    // nothing, and the synced tick stays.
    let tasks = shell.expect_bounds("Open task: Pay the ferryman", "the open task box");
    let ticked = NOTE.replacen("- [ ] Pay", "- [x] Pay", 1);
    let now = pair.write(|TestDraft { words, versions }| versions.reset(words, &ticked));
    let note = pair.note.clone();
    shell.update(move |_, window, cx| {
        note.follow(&now, window, cx);
        let at = tasks.center();
        // After this update (the page's own listeners update it), before the next draw.
        window.defer(cx, move |window, cx| {
            for input in pointer::click(at, gpui::MouseButton::Left, gpui::Modifiers::default(), 1)
            {
                window.dispatch_event(input, cx);
            }
        });
    });
    assert_eq!(
        pair.note_text(&mut shell),
        ticked,
        "a press on the box as painted before the sync leaves the synced tick"
    );
    pair.reset_note_at(&mut shell, NOTE, caret);
    // A press on a task box.
    let changes = pair.changes.get();
    let tasks = shell.expect_bounds("Open task: Pay the ferryman", "the open task box");
    shell.click_at(tasks.center());
    assert_eq!(
        pair.note_text(&mut shell),
        NOTE.replacen("- [ ] Pay", "- [x] Pay", 1),
        "the box changed one byte"
    );
    assert_eq!(pair.changes.get(), changes + 1, "the caller heard of it");
    assert_eq!(
        pair.note_selection(&mut shell),
        caret..caret,
        "the caret stayed"
    );
    drags(&mut shell);
    drawn_edges(&mut shell);
    long_drags(&mut shell);
    stale_frames(&mut shell);
    let pair = show(&mut shell, NOTE);
    // A3: a second press at the same place selects the word of the first press's byte, a third
    // that byte's line.
    let word = drawn(&mut shell, "The party left");
    // On the first line, clear of the links on the second.
    let at = gpui::point(
        word.left() + px(70.0),
        word.top() + Type::Prose.line_px() / 2.0,
    );
    shell.click_at_count(at, 1);
    let pressed = pair.note_selection(&mut shell).start;
    shell.click_at_count(at, 2);
    let (_, selection, _) = pair.state(&mut shell, Which::Note);
    assert!(
        selection.contains(&pressed),
        "the word of the pressed byte {pressed}: {selection:?}"
    );
    // By the text area's word rule (rule 1): letters and digits, or blanks (the blank after a
    // word is a word of its own).
    let chosen = &NOTE[selection.clone()];
    assert!(
        !chosen.is_empty()
            && (chosen.chars().all(char::is_alphanumeric) || chosen.chars().all(|c| c == ' ')),
        "one word: {chosen:?}"
    );
    shell.click_at_count(at, 3);
    let paragraph = NOTE.find("The party left").unwrap();
    let line_end = paragraph + NOTE[paragraph..].find('\n').unwrap();
    assert_eq!(
        pair.note_selection(&mut shell),
        paragraph..line_end,
        "the pressed line"
    );
    // A4: Shift+press on a drawn word extends the selection to it and opens the blocks between.
    let anchor = pair.note_selection(&mut shell).start;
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
    let frame = shell.expect_bounds("Note editor", "the frame");
    shell.click_at(gpui::point(frame.center().x, frame.bottom() - px(8.0)));
    assert_eq!(
        pair.note_selection(&mut shell),
        short.len()..short.len(),
        "the caret at the end"
    );
    // R2: a press's record holds only for the words it was made on: after words from elsewhere,
    // a third press does nothing to them (and no byte of the old words is used).
    let pair = show(&mut shell, "Ravens roam");
    let line = drawn(&mut shell, "Ravens roam");
    let position = gpui::point(line.left() + px(50.0), line.center().y);
    shell.click_at_count(position, 1);
    assert!(pair.note_selection(&mut shell).start > 1);
    shell.click_at_count(position, 2);
    pair.other_words(&mut shell, "A");
    shell.click_at_count(position, 3);
    assert_eq!(
        pair.note_text(&mut shell),
        "A",
        "the third press used no old byte"
    );
    // R3: one selection. A press with Alt (the key that adds a caret) places one caret, and a
    // letter typed then goes in once.
    let pair = show(&mut shell, "Raven Lark");
    pair.reset_note_at(&mut shell, "Raven Lark", 0);
    let at = shell
        .inspect(|cx| pair.note.bounds_at(6, cx))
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
    pair.reset_note_at(&mut shell, words, 5);
    shell.type_text("s");
    shell.type_in("Your roll for River", "3");
    shell.press("ctrl-z");
    assert_eq!(
        *pair.note_words.borrow(),
        words.replacen("Raven", "Ravens", 1),
        "Undo in the roll field left the note as it was"
    );
    // A block the caller manages is one muted line, `⋯` and its name, whatever its length,
    // and the caret opens it whole.
    MANAGED.with(|kept| kept.set(Some(managed)));
    let words = "Before.\n\n> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14\n\nAfter the data.\n";
    let pair = show(&mut shell, words);
    pair.reset_note_at(&mut shell, words, 0);
    let texts = shell.texts();
    let line = |mark: &str| {
        texts
            .iter()
            .find(|(drawn, _)| drawn.contains(mark))
            .map(|(_, bounds)| f32::from(bounds.top()))
    };
    let (Some(data), Some(after)) = (line("\u{22ef} Splat data"), line("After the data.")) else {
        panic!("the managed line and the next block are drawn: {texts:?}");
    };
    assert!(
        !texts.iter().any(|(drawn, _)| drawn.contains("hp: 12")),
        "the managed block's own words are not drawn"
    );
    assert!(
        after - data <= f32::from(Type::Prose.line_px()) * 2.0 + 1.0,
        "one line, and the blank line after it: {data} then {after}"
    );
    pair.reset_note_at(&mut shell, words, words.find("\n\n").unwrap() + 1);
    shell.press("down");
    shell.settle();
    assert!(
        pair.note_selection(&mut shell).start >= words.find("\n\nAfter").unwrap(),
        "Down crosses the managed data"
    );
    assert!(
        !shell.has_text(|text| text.contains("hp: 12")),
        "Down leaves managed data folded"
    );
    let inside = words.find("hp: 12").unwrap();
    pair.reset_note_at(&mut shell, words, inside);
    let seat = shell.inspect(|cx| pair.note.model(cx, |model| model.seat().unwrap().range()));
    let block = words.find("> [!note]").unwrap()..words.find("\n\nAfter").unwrap();
    assert_eq!(seat, block, "the caret opens the managed block whole");
    MANAGED.with(|kept| kept.set(None));
    // R1: each control held long acts as a click; the note link opens Lookup.
    let _art = controls_art(&mut shell);
    let words = controls_note("Shrine of Cinders");
    let pair = show(&mut shell, &words);
    pair.reset_note_at(&mut shell, &words, 0);
    long_presses_act(&mut shell, &pair.note, true);
    assert!(
        shell.lookup_open(),
        "R1: a note link held long opens Lookup"
    );
}

/// The open task box of `DRAG_NOTE`, by its name.
const DRAG_TASK: &str = "Open task: Pay the ferry";

/// A note for drags that fits the column (invented words): a paragraph, a task list with a
/// link, a table, a code block and a last line.
const DRAG_NOTE: &str = "Ash and elm stand by the gate.

- [ ] Pay the [ferry](https://example.com/ferry)
- Oats from the mill

| Name | HP |
| --- | --- |
| Wolf | 11 |

```
let toll = 3;
```

The end of the road.
";

/// R1: a press on a control holds it for its release, bound to the document it was pressed in.
/// The task box: a release after a drag back onto it does nothing; a release after a load of
/// other words, with its row moved, after new art or an own write, does nothing; a key in
/// between, or a release just off the box, does nothing; a press held long acts; a click acts and gives the note
/// the keyboard, and Ctrl+Z takes it back. Then the Roll button the same way.
fn held_controls(shell: &mut Shell, pair: &Pair) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let ticked = DRAG_NOTE.replacen("- [ ]", "- [x]", 1);
    // A drag back onto the box, quicker than a frame: the release is the drag's.
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let task = shell.expect_bounds(DRAG_TASK, "the open task box");
    let to = gpui::point(task.center().x + px(5.0), task.center().y);
    assert!(task.contains(&to));
    shell.mouse(Down, task.center(), none);
    shell.pointer_batch(vec![
        Move.event(to, none, gpui::MouseButton::Left),
        Up.event(to, none, gpui::MouseButton::Left),
    ]);
    assert_eq!(
        pair.note_text(shell),
        DRAG_NOTE,
        "R1: a drag back onto the box: it does not change"
    );
    let moved = format!("A new first line.\n\n{DRAG_NOTE}");
    let other = DRAG_NOTE.replacen("Ash", "Fir", 1);
    let own = DRAG_NOTE.replacen("gate", "gates", 1);
    for (case, now, wanted) in [
        ("other words", other.clone(), other.clone()),
        ("row moved", moved.clone(), moved.clone()),
        ("a key", DRAG_NOTE.to_owned(), DRAG_NOTE.to_owned()),
        (
            "just off the box",
            DRAG_NOTE.to_owned(),
            DRAG_NOTE.to_owned(),
        ),
        // The figures' art changed: the same words are resolved again, and the press held on
        // them acts.
        ("new art", DRAG_NOTE.to_owned(), ticked.clone()),
        ("an own write", own.clone(), own.clone()),
        // A click at the same point acts; a press held long is still a click.
        ("a click", DRAG_NOTE.to_owned(), ticked.clone()),
        ("held long", DRAG_NOTE.to_owned(), ticked.clone()),
    ] {
        // The caret where a load leaves it (its end), so no other block opens under the press.
        let end = DRAG_NOTE.len();
        pair.reset_note_at(shell, DRAG_NOTE, end);
        let task = shell.expect_bounds(DRAG_TASK, "the open task box");
        // Inside the box, near its right edge (its last pixel column is the words': a click
        // there misses the box).
        let at = gpui::point(task.right() - px(2.0), task.center().y);
        shell.mouse(Down, at, none);
        let release = match case {
            "a key" => {
                shell.press("escape");
                at
            }
            "just off the box" => {
                // One pixel past the box, within the slop of a click.
                let off = gpui::point(at.x + px(3.0), at.y);
                shell.mouse(Move, off, none);
                off
            }
            "new art" => {
                shell.update_and_notify(|root| {
                    crate::art::use_index(&root.ctx, std::sync::Arc::default());
                });
                at
            }
            "an own write" => {
                pair.own(shell, &now, end);
                at
            }
            "held long" => {
                shell.wait(std::time::Duration::from_millis(1500));
                at
            }
            "a click" => at,
            _ => {
                pair.loaded_words(shell, &now);
                shell.wait(std::time::Duration::from_millis(250));
                at
            }
        };
        shell.mouse(Up, release, none);
        assert_eq!(pair.note_text(shell), wanted, "R1: a held task box, {case}");
    }
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    shell.click(DRAG_TASK);
    assert!(
        shell.read_window(|window, cx| pair.note.focused(window, cx)),
        "the box gave the note the keyboard"
    );
    assert_eq!(pair.note_text(shell), ticked, "a click ticks it");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(shell), DRAG_NOTE, "Ctrl+Z takes it back");
    // The Roll button: rolls only at a click in the document it was pressed in.
    let words = "Open here.\n\n<!-- splat:rolls key=forced_trip dice=1d20 -->\n\n| d20 | Result |\n| --- | --- |\n| 1-20 | Arrival. |\n\nDistant trees.";
    let pair = show(shell, words);
    let rolled = |shell: &mut Shell| shell.has_target(super::super::markdown::ROLL_RESULT);
    for case in ["drag", "just off", "a key", "other words", "click"] {
        pair.reset_note_at(shell, words, 0);
        let button = shell.expect_bounds("Roll 1d20", "the Roll button");
        let at = if case == "just off" {
            gpui::point(button.right() - px(2.0), button.center().y)
        } else {
            button.center()
        };
        shell.mouse(Down, at, none);
        assert!(!rolled(shell), "no roll at the press ({case})");
        let release = match case {
            "drag" => {
                let to = drawn(shell, "Distant trees").center();
                shell.mouse(Move, to, none);
                to
            }
            "just off" => {
                let off = gpui::point(at.x + px(3.0), at.y);
                shell.mouse(Move, off, none);
                off
            }
            "a key" => {
                shell.press("escape");
                at
            }
            "other words" => {
                let changed = words
                    .replace("forced_trip", "ferry_roll")
                    .replace("1d20", "1d12")
                    .replace("1-20", "1-12");
                pair.loaded_words(shell, &changed);
                shell.wait(std::time::Duration::from_millis(250));
                at
            }
            _ => at,
        };
        shell.mouse(Up, release, none);
        assert_eq!(
            rolled(shell),
            case == "click",
            "R1: the Roll button, {case}"
        );
    }
    let same = words.replace("forced_trip", "ferry_two");
    let pair = show(shell, &same);
    let at = shell.expect_bounds("Roll 1d20", "the Roll button").center();
    // R5: Shift+press on the Roll button then a drag keeps the selection's anchor.
    pair.reset_note_at(shell, &same, 0);
    shell.mouse(Down, at, gpui::Modifiers::shift());
    let to = drawn(shell, "Distant trees").center();
    shell.mouse(Move, to, gpui::Modifiers::shift());
    shell.mouse(Up, to, gpui::Modifiers::shift());
    assert_eq!(
        pair.note_selection(shell).start,
        0,
        "R5: Shift+press on the Roll button keeps the anchor"
    );
    // R5: the same from a task box; the box does not change.
    let pair = show(shell, DRAG_NOTE);
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let task = shell.expect_bounds(DRAG_TASK, "the open task box").center();
    shell.mouse(Down, task, gpui::Modifiers::shift());
    let to = drawn(shell, "The end of the road").center();
    shell.mouse(Move, to, gpui::Modifiers::shift());
    shell.mouse(Up, to, gpui::Modifiers::shift());
    let (words, selection, _) = pair.state(shell, Which::Note);
    assert_eq!(
        (words.as_str(), selection.start),
        (DRAG_NOTE, 0),
        "R5: Shift+press on a task box keeps the anchor and leaves the box"
    );
}

/// A note with each control the note editor draws (invented words): a task box, a note link to
/// `link` shown as `Gate map`, a figure, and a Roll button with its table.
pub(crate) fn controls_note(link: &str) -> String {
    format!(
        "## What happened\n\nAt the gate.\n\n- [ ] Shut the gate\n\nGo to [[{link}|Gate map]] today.\n\n*Watchtower* ([image](https://a/watchtower.png))\n\n<!-- splat:rolls key=gate_check dice=1d20 -->\n\n| d20 | Result |\n| --- | --- |\n| 1-20 | Arrival. |\n\nLast line."
    )
}

/// An art index with one image, the figure of `controls_note`; it holds while the folder lives.
pub(crate) fn controls_art(shell: &mut Shell) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("a folder");
    std::fs::create_dir(root.path().join("Figures")).expect("the figures folder");
    image::DynamicImage::new_rgb8(40, 20)
        .save(root.path().join("Figures/map.png"))
        .expect("the image");
    std::fs::write(
        root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/watchtower.png\":\"Figures/map.png\"}}\n```\n",
    )
    .expect("the art file");
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update_and_notify(|root| {
        crate::art::use_index(&root.ctx, index);
    });
    root
}

/// R1 in a host: each control of `controls_note` in `note`, pressed, held past a long press's
/// time and released, acts as a click does. The task box ticks; the Roll button rolls (`rolls`:
/// the host draws it; Lookup keeps only the table in view); the figure opens full size;
/// the note link follows (the caller checks where it went).
pub(crate) fn long_presses_act(shell: &mut Shell, note: &NoteHandle, rolls: bool) {
    use crate::gui::harness::MouseInput::{Down, Up};
    let none = gpui::Modifiers::default();
    // The campaign's index is in first: one that lands during a long hold prepares the words
    // again, and the release rightly does nothing.
    shell.expect_index();
    {
        shell.update(|_, window, cx| note.set_caret(0, window, cx));
    }
    let hold = |shell: &mut Shell, label: &str| {
        let at = shell.scroll_into_view(label);
        shell.mouse(Down, at, none);
        shell.wait(std::time::Duration::from_millis(1300));
        shell.mouse(Up, at, none);
    };
    hold(shell, "Open task: Shut the gate");
    let ticked = shell.inspect(|cx| note.read(cx).words.contains("- [x] Shut the gate"));
    assert!(ticked, "R1: a task box held long ticks");
    if rolls {
        hold(shell, "Roll 1d20");
        assert!(
            shell.has_target(super::super::markdown::ROLL_RESULT),
            "R1: a Roll button held long rolls"
        );
    } else {
        assert!(
            shell.inspect(|cx| note
                .read(cx)
                .words
                .contains("<!-- splat:rolls key=gate_check dice=1d20 -->"))
                && !shell.has_text(|words| words.contains("Splat rolls")),
            "the roll marker stays in the source without adding a line before the table"
        );
    }
    hold(shell, "Watchtower");
    assert!(
        shell.has_target(super::super::markdown::FULL_SIZE),
        "R1: a figure held long opens full size"
    );
    shell.press("escape");
    hold(shell, "Gate map");
}

/// R3 and R4 on a note taller than its column (a hundred rows): the head follows what the wheel
/// moves under a pointer at rest; quiet frames with the button held and the wheel at rest work
/// out nothing; the column scrolls only in the editor's own paints, so it stops when the editor
/// is not drawn, when another window takes the mouse, at a release over a dialog, when the
/// pointer comes back inside, at a load and at the column's end.
fn long_drags(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let words: String = (0..100)
        .map(|n| format!("Row {n} is on the road.\n\n"))
        .collect();
    let pair = show(shell, &words);
    let note = pair.note.clone();
    let offset = |shell: &mut Shell| shell.inspect(|cx| note.scroll(cx).offset().y);
    let pointed = || super::POINTED.get();
    // A press on the first row, held 140 px below the column's top.
    let hold = |shell: &mut Shell, pair: &Pair| {
        pair.reset_note_at(shell, &words, 0);
        let (bounds, start) = shell.inspect(|cx| {
            let word = pair.note.bounds_at(2, cx).expect("the first row");
            (
                pair.note.scroll(cx).bounds(),
                gpui::point(word.left(), word.center().y),
            )
        });
        let held = gpui::point(start.x, bounds.top() + px(140.0));
        shell.mouse(Down, start, none);
        shell.mouse(Move, held, none);
        (bounds, held)
    };
    // R3: the wheel moves the rows under the pointer at rest: the head follows, and the release
    // and a letter act on what the pointer shows.
    let (_, held) = hold(shell, &pair);
    let before = pair.note_selection(shell);
    let top = offset(shell);
    shell.scroll(
        held,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-155.0))),
        none,
    );
    let want = stop_under(shell, &note, held);
    assert!(
        offset(shell) < top && want > before.end,
        "the wheel moved the rows"
    );
    assert_eq!(
        pair.note_selection(shell),
        before.start..want,
        "R3: the head followed the rows under the pointer"
    );
    // Quiet frames with the wheel at rest: nothing is worked out again.
    let count = pointed();
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.notify());
        shell.settle();
    }
    assert_eq!(
        pointed(),
        count,
        "R3: a quiet frame after the wheel reads no point"
    );
    shell.mouse(Up, held, none);
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        format!("{}Q{}", &words[..before.start], &words[want..]),
        "R3: the letter replaced what the pointer showed"
    );
    let asked = || super::FRAMES_ASKED.get();
    let frame = |hz: f64| std::time::Duration::from_secs_f64(1.0 / hz);
    // R4: the column scrolls by the time between frames, not by their count: one second past
    // its bottom moves it as far at 60 frames a second as at 144. Held inside, and after the
    // release, no frame is asked for.
    let mut distances = Vec::new();
    for hz in [60.0, 144.0] {
        let (bounds, held) = hold(shell, &pair);
        let count = asked();
        for _ in 0..hz as usize {
            shell.display_frame(frame(hz));
        }
        assert_eq!(
            asked(),
            count,
            "R4: held inside at {hz} Hz, no frame is asked for"
        );
        let below = gpui::point(held.x, bounds.bottom() + px(4.0));
        shell.mouse(Move, below, none);
        let top = offset(shell);
        for _ in 0..hz as usize {
            shell.display_frame(frame(hz));
        }
        distances.push(f32::from(top - offset(shell)));
        shell.mouse(Up, below, none);
        let count = asked();
        for _ in 0..hz as usize {
            shell.display_frame(frame(hz));
        }
        assert_eq!(
            asked(),
            count,
            "R4: after the release at {hz} Hz, no frame is asked for"
        );
    }
    assert!(
        distances[0] > 100.0 && (distances[0] - distances[1]).abs() < 3.0,
        "R4: one second past the edge scrolls as far at 60 Hz as at 144 Hz: {distances:?}"
    );
    // The pointer far below the column, past the rows built near the view, with the note going on
    // below them: the head is the byte of the column's last row shown, never the note's end; the
    // edge scroll then brings the next rows, and the head goes on with them.
    let (bounds, held) = hold(shell, &pair);
    let far = gpui::point(held.x, bounds.bottom() + bounds.size.height * 2.0);
    shell.mouse(Move, far, none);
    let edge = gpui::point(held.x, bounds.bottom() - px(1.0));
    let shown_last = stop_under(shell, &note, edge);
    let head = pair.note_selection(shell).end;
    assert!(
        head < words.len() && head == shown_last,
        "far below the column, the head is the last row shown ({shown_last}), not the note's \
         end ({}): {head}",
        words.len()
    );
    for _ in 0..30 {
        shell.display_frame(frame(60.0));
    }
    let later = pair.note_selection(shell).end;
    assert!(
        head < later && later < words.len(),
        "the edge scroll brought the next rows: {head} then {later}"
    );
    shell.mouse(Up, far, none);
    // A right press and release during a hold: over the open block, the text area's menu opens
    // at the pointer and the hold ends there (the DM's move), so the left release after it
    // changes nothing more. Over a drawn row the frame takes the keyboard, which ends the hold
    // as a blur does; the keyboard comes back to the open block.
    let holding = |shell: &mut Shell| shell.inspect(|cx| note.model(cx, |model| model.holding()));
    let (_, held) = hold(shell, &pair);
    let open = {
        let word = shell
            .inspect(|cx| note.bounds_at(6, cx))
            .expect("the open block");
        gpui::point(word.left(), word.center().y)
    };
    shell.mouse(Move, open, none);
    assert!(holding(shell), "a hold");
    mouse_batch(shell, Right, &[(Down, open), (Up, open)]);
    let menu = shell.inspect(|cx| note.input(cx).read(cx).context_menu_offset());
    assert!(
        menu.is_some(),
        "a right press on the open block during a hold opens the text area's menu"
    );
    assert!(!holding(shell), "and ends the hold");
    let ended = pair.note_selection(shell);
    shell.mouse(Up, held, none);
    assert_eq!(
        pair.note_selection(shell),
        ended,
        "the left release after it changes nothing more"
    );
    shell.press("escape");
    let (_, held) = hold(shell, &pair);
    mouse_batch(shell, Right, &[(Down, held), (Up, held)]);
    assert!(
        !holding(shell),
        "a right press on a drawn row ends the hold"
    );
    let ended = pair.state(shell, Which::Note);
    shell.mouse(Up, held, none);
    assert_eq!(
        pair.state(shell, Which::Note),
        ended,
        "the left release after it changes nothing more"
    );
    let note_focus = {
        shell.read_window(|window, cx| note.input(cx).read(cx).focus_handle(cx).is_focused(window))
    };
    assert!(note_focus, "the open block has the keyboard");
    shell.press("escape");
    // R4: the editor is not drawn (its host went) during a drag past the edge, and the release
    // comes then: the column does not scroll and the selection stays; drawn again, the first
    // move ends the drag. The same when the keyboard stays on the hidden text area (no blur
    // comes).
    let still = |shell: &mut Shell| (pair.note_selection(shell), offset(shell), asked());
    for keyboard in [false, true] {
        let (bounds, held) = hold(shell, &pair);
        let below = gpui::point(held.x, bounds.bottom() + px(20.0));
        shell.mouse(Move, below, none);
        for _ in 0..4 {
            shell.display_frame(frame(60.0));
        }
        assert!(offset(shell) < px(0.0), "the column was scrolling");
        let focus = shell.inspect(|cx| note.input(cx).read(cx).focus_handle(cx));
        let view = shell.update(move |root, _, cx| {
            let view = root.pages.reader.preview.take().expect("the view");
            if keyboard {
                root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
                    use gpui::InteractiveElement as _;
                    gpui::div().track_focus(&focus).into_any_element()
                }));
            }
            cx.notify();
            view
        });
        shell.mouse(Up, below, none);
        let hidden = still(shell);
        shell.wait(std::time::Duration::from_secs(1));
        assert_eq!(
            still(shell),
            hidden,
            "R4: a hidden editor does not scroll or select (keyboard kept: {keyboard})"
        );
        shell.update_and_notify(move |root| root.pages.reader.preview = Some(view));
        for _ in 0..60 {
            shell.display_frame(frame(60.0));
        }
        let away = gpui::point(below.x, bounds.center().y);
        shell.pointer_batch(vec![pointer::moved(away, None, none)]);
        let shown = still(shell);
        shell.wait(std::time::Duration::from_secs(1));
        assert_eq!(
            still(shell),
            shown,
            "R4: drawn again, a move with the button up ends it (keyboard kept: {keyboard})"
        );
    }
    // Another window takes the mouse and the keyboard: the drag ends.
    let (bounds, held) = hold(shell, &pair);
    shell.mouse(Move, gpui::point(held.x, bounds.bottom() + px(20.0)), none);
    shell.focus_window_again();
    let switched = (offset(shell), asked());
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        (offset(shell), asked()),
        switched,
        "R4: another window ends the scroll and its frames"
    );
    // A release over a dialog that opened over the editor: the drag ends.
    let (bounds, held) = hold(shell, &pair);
    let below = gpui::point(held.x, bounds.bottom() + px(20.0));
    shell.mouse(Move, below, none);
    shell.update(|root, _, cx| {
        let editor = root.pages.reader.preview.take().expect("the view");
        root.pages.reader.preview = Some(Rc::new(move |root, window, cx| {
            gpui::div()
                .child(editor(root, window, cx))
                .child(
                    crate::gui::kit::Dialog::new("drag-modal", "A dialog")
                        .on_escape(|_, _| {})
                        .present(window, cx),
                )
                .into_any_element()
        }));
        cx.notify();
    });
    shell.mouse(Up, below, none);
    let released = (offset(shell), asked());
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        (offset(shell), asked()),
        released,
        "R4: a release over a dialog ends the scroll and its frames"
    );
    let pair = show(shell, &words);
    let note = pair.note.clone();
    // Back inside, the column stops; a load ends the drag; at the column's end nothing goes on.
    let (bounds, held) = hold(shell, &pair);
    let outside = gpui::point(held.x, bounds.bottom() + px(30.0));
    shell.mouse(Move, outside, none);
    shell.mouse(Move, held, none);
    let count = (pointed(), asked());
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        (pointed(), asked()),
        count,
        "R4: back inside, the scroll stops"
    );
    shell.mouse(Move, outside, none);
    let next = pair.draft.borrow().words.replace("Row 0", "Day 0");
    pair.loaded_words(shell, &next);
    let count = (pointed(), asked());
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        (pointed(), asked()),
        count,
        "R4: a load ends the drag and its scroll"
    );
    shell.mouse(Up, outside, none);
    let start = {
        shell.update(|_, window, cx| {
            note.set_caret(0, window, cx);
            note.bounds_at(0, cx).expect("the first row").center()
        })
    };
    shell.mouse(Down, start, none);
    let above = gpui::point(start.x, bounds.top() - px(50.0));
    shell.mouse(Move, above, none);
    shell.wait(std::time::Duration::from_millis(100));
    let count = (pointed(), asked());
    shell.wait(std::time::Duration::from_millis(100));
    assert_eq!(
        (pointed(), asked()),
        count,
        "R4: at the column's end, nothing goes on"
    );
    shell.mouse(Up, above, none);
}

/// S1 to S4: the pointer's state is worked out only on a frame that shows the model as it is, and
/// only while the selection is the one it set. Events before the next paint (a press, its moves
/// and its release in one dispatch) wait for that paint; a key that sets the selection during a
/// press or a drag ends it; a second press counts only on the frame the first was made on; a
/// right button does not end the left button's held control. And the double press's rule: a
/// word's end belongs to the word.
fn stale_frames(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    // S1: the second paragraph open; a press on the first (drawn), a move onto the open one and
    // the release before a paint: the release waits for the frame that shows the press.
    let words = "Birches by the path\n\nOld map on the table";
    let pair = show(shell, words);
    let note = pair.note.clone();
    let open = words.find("map").unwrap();
    pair.reset_note_at(shell, words, open);
    let first = drawn(shell, "Birches");
    let from = gpui::point(first.left(), first.center().y);
    let to = {
        shell.inspect(|cx| {
            let bounds = note.bounds_at(open, cx).expect("the open block");
            gpui::point(bounds.left(), bounds.center().y)
        })
    };
    mouse_batch(shell, Left, &[(Down, from), (Move, to), (Up, to)]);
    assert_eq!(
        pair.note_selection(shell),
        0..open,
        "S1: a quick drag from drawn words into the open block"
    );
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        format!("Q{}", &words[open..]),
        "and a letter"
    );
    // S1: in a drag, a move into the next paragraph and back, and the release, before a paint.
    let anchor = words.find("by").unwrap();
    let path = words.find("path").unwrap();
    pair.reset_note_at(shell, words, anchor);
    let (from, next, last) = {
        shell.inspect(|cx| {
            let place = |at| {
                let bounds = note.bounds_at(at, cx).expect("the open block");
                gpui::point(bounds.left(), bounds.center().y)
            };
            (place(anchor), place(anchor + 2), place(path))
        })
    };
    let map = drawn(shell, "Old map");
    let over = gpui::point(map.left() + px(1.0), map.center().y);
    shell.mouse(Down, from, none);
    shell.mouse(Move, next, none);
    mouse_batch(shell, Left, &[(Move, over), (Move, last), (Up, last)]);
    assert_eq!(
        pair.note_selection(shell),
        anchor..path,
        "S1: the release reads the frame that shows the last move"
    );
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        format!("{}Q{}", &words[..anchor], &words[path..]),
        "and a letter replaces only that"
    );
    // S2: a key that sets the selection during a drag ends it; the release changes nothing.
    let pair = show(shell, DRAG_NOTE);
    let note = pair.note.clone();
    let gate = DRAG_NOTE.find("gate").unwrap();
    for (key, wanted) in [
        (
            "left",
            (
                gate..gate,
                format!("{}Q{}", &DRAG_NOTE[..gate], &DRAG_NOTE[gate..]),
            ),
        ),
        (
            "right",
            (
                gate + 4..gate + 4,
                format!("{}Q{}", &DRAG_NOTE[..gate + 4], &DRAG_NOTE[gate + 4..]),
            ),
        ),
        ("ctrl-a", (0..DRAG_NOTE.len(), "Q".to_owned())),
        // Escape drops the selection at its active end. The release must not restore it.
        (
            "escape",
            (
                gate + 4..gate + 4,
                format!("{}Q{}", &DRAG_NOTE[..gate + 4], &DRAG_NOTE[gate + 4..]),
            ),
        ),
        // Copy leaves the selected bytes in place.
        (
            "ctrl-c",
            (
                gate..gate + 4,
                format!("{}Q{}", &DRAG_NOTE[..gate], &DRAG_NOTE[gate + 4..]),
            ),
        ),
    ] {
        pair.reset_note_at(shell, DRAG_NOTE, 0);
        let (from, to) = {
            shell.inspect(|cx| {
                let place = |at| {
                    let bounds = note.bounds_at(at, cx).expect("the open block");
                    gpui::point(bounds.left(), bounds.center().y)
                };
                // End inside the right half of the e. At the exact left edge of
                // the final dot, Kit can select the dot too (tested separately).
                let mut end = place(gate + 4);
                end.x -= (end.x - place(gate + 3).x) / 4.;
                (place(gate), end)
            })
        };
        shell.mouse(Down, from, none);
        shell.mouse(Move, to, none);
        assert_eq!(
            pair.note_selection(shell),
            gate..gate + 4,
            "the drag over gate"
        );
        shell.press(key);
        assert_eq!(
            pair.note_selection(shell),
            wanted.0,
            "S2: {key} during the hold"
        );
        shell.mouse(Up, to, none);
        assert_eq!(
            pair.note_selection(shell),
            wanted.0,
            "S2: {key} during a drag: the release keeps the selection the key left"
        );
        shell.type_text("Q");
        assert_eq!(pair.note_text(shell), wanted.1, "S2: {key}, then a letter");
    }
    // S2: a key during a press on words (Shift+End), or on a control, then a move: no drag.
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let from = {
        shell.inspect(|cx| {
            let bounds = note.bounds_at(4, cx).expect("the open block");
            gpui::point(bounds.left(), bounds.center().y)
        })
    };
    shell.mouse(Down, from, none);
    shell.press("shift-end");
    let keyed = pair.note_selection(shell);
    shell.mouse(Move, gpui::point(from.x + px(10.0), from.y), none);
    shell.mouse(Up, gpui::point(from.x + px(10.0), from.y), none);
    assert_eq!(
        pair.note_selection(shell),
        keyed,
        "S2: Shift+End during a press: the move does not drag"
    );
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let task = shell.expect_bounds(DRAG_TASK, "the open task box").center();
    shell.mouse(Down, task, none);
    shell.press("ctrl-a");
    let to = drawn(shell, "The end of the road").center();
    shell.mouse(Move, to, none);
    shell.mouse(Up, to, none);
    // (The box has the keyboard: the key is the box's, and the note's caret stays.)
    assert_eq!(
        pair.note_selection(shell),
        0..0,
        "S2: a key during a press on a control: the move does not drag"
    );
    // S4: the right button pressed and released over a held task box ends nothing of it.
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let task = shell.expect_bounds(DRAG_TASK, "the open task box").center();
    shell.mouse(Down, task, none);
    mouse_batch(shell, Right, &[(Down, task), (Up, task)]);
    assert_eq!(
        pair.note_text(shell),
        DRAG_NOTE,
        "S4: the right release does not tick the box"
    );
    shell.mouse(Up, task, none);
    // A press that ends without its release ends the held box too: the window stops being the
    // active one, a load (of the same words), or the keyboard leaves during a drag from the box
    // that comes back to it. The release the window still gets ticks nothing.
    for case in ["window", "load", "blur"] {
        pair.reset_note_at(shell, DRAG_NOTE, 0);
        let task = shell.expect_bounds(DRAG_TASK, "the open task box").center();
        shell.mouse(Down, task, none);
        match case {
            "window" => shell.focus_window_again(),
            "load" => {
                pair.loaded_words(shell, DRAG_NOTE);
            }
            _ => {
                let away = drawn(shell, "The end of the road").center();
                shell.mouse(Move, away, none);
                shell.update(|root, window, cx| window.focus(&root.focus, cx));
                shell.mouse(Move, task, none);
            }
        }
        shell.mouse(Up, task, none);
        assert_eq!(
            pair.note_text(shell),
            DRAG_NOTE,
            "a press ended by the {case} does not tick the box at its release"
        );
    }
    // The double press, by the library text area's word rule (rule 1): at a word's end (the
    // stop after `The`) the blank after it; in a number with a dot, the digits before the dot.
    let words = "The gate's key is red.  Coin: 3.50 GP.";
    let pair = show(shell, words);
    let coin = words.find("3.50").unwrap();
    for (at, wanted, what) in [
        (3, 3..4, "at a word's end: the blank after it"),
        (coin, coin..coin + 1, "in 3.50: the 3"),
    ] {
        pair.reset_note_at(shell, words, 0);
        let at = shell.inspect(|cx| {
            let bounds = pair.note.bounds_at(at, cx).expect("the open block");
            gpui::point(bounds.left() + px(0.5), bounds.center().y)
        });
        shell.click_at_count(at, 1);
        shell.click_at_count(at, 2);
        assert_eq!(pair.note_selection(shell), wanted, "a double press {what}");
    }
    // S3: a second press counts only on the frame the first was made on: after the wheel, a
    // load or an edit, it is a first press where the pointer is.
    let words: String = (0..75)
        .map(|n| format!("Lantern{n} on the riverbank.\n\n"))
        .collect();
    let pair = show(shell, &words);
    let note = pair.note.clone();
    for case in ["wheel", "load", "edit"] {
        pair.reset_note_at(shell, &words, 0);
        let at = {
            shell.inspect(|cx| {
                let bounds = note.bounds_at(2, cx).expect("the first row");
                gpui::point(bounds.left(), bounds.center().y)
            })
        };
        shell.click_at_count(at, 1);
        match case {
            "wheel" => {
                shell.scroll(
                    at,
                    gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-50.0))),
                    none,
                );
            }
            "load" => {
                let now = words.replacen("on the", "by the", 1);
                pair.loaded_words(shell, &now);
            }
            // A letter at the caret the first press left (the view stays).
            _ => shell.type_text("x"),
        }
        let wanted = stop_under(shell, &note, at);
        shell.click_at_count(at, 2);
        let (now, selection, _) = pair.state(shell, Which::Note);
        assert!(
            selection.contains(&wanted) || selection.end == wanted,
            "S3: after the {case}, the second press acts at the pointer ({wanted}): {selection:?}"
        );
        assert!(
            now[selection.clone()].chars().all(char::is_alphanumeric),
            "S3: one word ({case}): {:?}",
            &now[selection]
        );
    }
    // A paint that moves the document (here a narrower column, so the rows wrap again) while a
    // drag is held and the pointer is at rest: the head is worked out again where the pointer
    // is, and a letter replaces what is under it now.
    let words = "Ash and elm and birch stand by the gate of the old mill, and the slow river \
                 turns its wheel under a grey sky all day long.\n\nThe end of the road";
    let pair = show(shell, words);
    let note = pair.note.clone();
    pair.reset_note_at(shell, words, 0);
    let (from, held) = {
        let end = words.find("long").unwrap();
        shell.inspect(|cx| {
            let first = note.bounds_at(4, cx).expect("the open block");
            let last = note.bounds_at(end, cx).expect("the open block");
            (
                gpui::point(first.left(), first.center().y),
                gpui::point(last.left() + px(0.5), last.center().y),
            )
        })
    };
    shell.mouse(Down, from, none);
    shell.mouse(Move, held, none);
    let before = pair.note_selection(shell);
    NOTE_WIDTH.with(|kept| kept.set(320.0));
    shell.update(|_, window, _| window.refresh());
    let under = stop_under(shell, &note, held);
    assert_ne!(
        before.end, under,
        "the narrower column puts another byte under the pointer"
    );
    assert_eq!(
        pair.note_selection(shell),
        4..under,
        "a paint that moved the document works the head out again"
    );
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        format!("{}Q{}", &words[..4], &words[under..]),
        "a letter replaces what is under the pointer"
    );
    shell.mouse(Up, held, none);
    NOTE_WIDTH.with(|kept| kept.set(520.0));
    shell.update(|_, window, _| window.refresh());
}

/// R7's layout checks, independent of the editor's answer for a point: a drag from the note's
/// start held on a quote's bar, left of a list item's mark, on a table's border, past the last
/// line (no line break at its end), in the gap between two blocks, on a section rule, and right
/// of a soft-wrapped row, each holds its head at the byte the layout says (each from the same
/// frame: the note open at its start).
fn drawn_edges(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let words = "Top words.\n\n> Quote face.\n\n- Oats in a sack\n\n| Who | Where |\n| --- | --- |\n| Wolf | Den |\n\n---\n\nLast words.";
    let pair = show(shell, words);
    pair.reset_note_at(shell, words, 0);
    let note = pair.note.clone();
    // A drag from the note's start held at `position` on that frame: the hold's head there.
    let pressed = |shell: &mut Shell, text: &str, position: gpui::Point<gpui::Pixels>| {
        pair.reset_note_at(shell, text, 0);
        let start = shell.inspect(|cx| {
            let first = pair.note.bounds_at(0, cx).expect("the open block");
            gpui::point(first.left(), first.center().y)
        });
        shell.mouse(Down, start, none);
        shell.mouse(Move, position, none);
        let (holding, head) = shell.inspect(|cx| {
            pair.note.model(cx, |model| {
                (
                    model.holding(),
                    model.selection().map(|held| held.head.get()),
                )
            })
        });
        shell.mouse(Up, position, none);
        assert!(holding, "a drag to {position:?} holds");
        head.expect("a held head")
    };
    for (shown, wanted, x) in [
        ("Quote face.", "Quote", -4.0),
        ("Oats in a sack", "Oats", -5.0),
        ("Wolf", "| Wolf", 0.0),
    ] {
        pair.reset_note_at(shell, words, 0);
        let bounds = drawn(shell, shown);
        let at = gpui::point(bounds.left() + px(x), bounds.center().y);
        assert_eq!(
            Some(pressed(shell, words, at)),
            words.find(wanted),
            "left of {shown:?}: its row's start"
        );
    }
    pair.reset_note_at(shell, words, 0);
    let last = drawn(shell, "Last words.");
    assert_eq!(
        pressed(
            shell,
            words,
            gpui::point(last.right() + px(16.0), last.center().y)
        ),
        words.len(),
        "right of the last line, which has no line break"
    );
    pair.reset_note_at(shell, words, 0);
    let (oats, quote) = (drawn(shell, "Oats in a sack"), drawn(shell, "Quote face."));
    let gap = gpui::point(oats.left(), (quote.bottom() + oats.top()) / 2.0);
    let hit = pressed(shell, words, gap);
    assert!(
        (words.find("face.").unwrap() + 5..=words.find("Oats").unwrap()).contains(&hit),
        "in the gap between two blocks: {hit}"
    );
    pair.reset_note_at(shell, words, 0);
    let rule = words.find("---\n\nLast").unwrap();
    let row = shell.inspect(|cx| note.drawn_point(rule, cx).expect("the rule's row"));
    assert_eq!(
        pressed(
            shell,
            words,
            gpui::point(row.x + px(60.0), row.y + Type::Prose.line_px() / 2.0)
        ),
        rule,
        "on a section rule"
    );
    pair.reset_note_at(shell, words, 0);
    let (head, wolf) = (drawn(shell, "Who"), drawn(shell, "Wolf"));
    assert_eq!(
        Some(pressed(
            shell,
            words,
            gpui::point(head.left() - px(1.0), wolf.center().y)
        )),
        words.find("| Wolf"),
        "on a table's border"
    );
    let text = "standing by the ferry ".repeat(12);
    pair.reset_note_at(shell, &text, 0);
    let (wrap, right) = {
        shell.inspect(|cx| {
            let first = note.bounds_at(0, cx).expect("the first letter");
            let wrap = (1..text.len())
                .find(|at| {
                    note.bounds_at(*at, cx)
                        .is_some_and(|b| b.top() > first.top())
                })
                .expect("a soft wrap");
            (
                wrap,
                gpui::point(note.scroll(cx).bounds().right() - px(1.0), first.center().y),
            )
        })
    };
    // As the library text area reads it: right of a soft-wrapped row is the byte the next
    // row starts at.
    assert_eq!(
        pressed(shell, &text, right),
        wrap,
        "right of a soft-wrapped row: the next row's first byte"
    );
    // A quote inside a list item, a list after it and a last paragraph: a press on the first
    // stop of each drawn row puts the caret at that stop's byte; a drag from the open quote's
    // first line to its last selects between them.
    let words = "Upstream.\n\n- > Otters swim here.\n  > Across two lines.\n\n- Gather the ropes\n\nTurn back.";
    let pair = show(shell, words);
    let note = pair.note.clone();
    for word in ["Otters", "Gather", "Turn"] {
        pair.reset_note_at(shell, words, 0);
        let wanted = words.find(word).expect("the word");
        let at = {
            shell.inspect(|cx| {
                note.drawn_stops(cx)
                    .into_iter()
                    .find(|stop| stop.0 == wanted)
                    .map(|(_, x, top, _)| {
                        gpui::point(x + px(0.5), top + Type::Prose.line_px() / 2.0)
                    })
            })
        }
        .expect("a stop at the word");
        shell.mouse(Down, at, none);
        shell.mouse(Up, at, none);
        assert_eq!(
            pair.note_selection(shell),
            wanted..wanted,
            "a press on the first stop of {word}"
        );
    }
    let first = words.find("Otters").expect("the quote");
    let last = words.find("Across").expect("its second line") + 4;
    pair.reset(shell, Which::Note, words, first..last, false);
    let (from, to) = {
        shell.inspect(|cx| {
            let stop = |at| {
                let bounds = note.bounds_at(at, cx).expect("the open quote");
                gpui::point(bounds.left(), bounds.center().y)
            };
            (stop(first), stop(last))
        })
    };
    shell.mouse(Down, from, none);
    shell.mouse(Move, to, none);
    shell.mouse(Up, to, none);
    assert_eq!(
        pair.note_selection(shell),
        first..last,
        "a drag over the open quote's lines"
    );
}

/// D1 to D8: the editor owns every drag. The anchor is the pressed character and the head the
/// note's byte under the pointer (the editor's one answer for a point, read in the frame on
/// screen before each move), in any block and outside the text; the blocks the selection
/// touches show as source. Each case compares with that answer, so a drag that stops at a
/// block's edge, or a head read from another layout, fails.
fn drags(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let pair = show(shell, DRAG_NOTE);
    let note = pair.note.clone();
    let under =
        |shell: &mut Shell, position: gpui::Point<gpui::Pixels>| stop_under(shell, &note, position);
    let seat = |shell: &mut Shell| {
        shell.inspect(|cx| note.model(cx, |model| model.seat().map(|seat| seat.range())))
    };
    let selection = |shell: &mut Shell| {
        let (words, selection, reversed) = pair.state(shell, Which::Note);
        assert_eq!(words, DRAG_NOTE, "a drag changes no word");
        (selection, reversed)
    };
    // The selection a hold from `anchor` to `head` ends with: grown to take both marks of a
    // pair or neither (the model's rule, checked there). Every hold here reaches past the seat
    // it held, so the seat does not matter.
    let ended = |shell: &mut Shell, anchor: usize, head: usize| {
        shell.inspect(|cx| {
            note.model(cx, |model| {
                let drawn = model.drawn_range(anchor, head, None);
                (drawn.range(), drawn.reversed())
            })
        })
    };
    // During a hold: the seat is the one before the press, and the Reader shows the selection
    // less the seat.
    let holds = |shell: &mut Shell, seat_before: Option<Range<usize>>, case: &str| {
        let (holding, seat, selection, shown) = shell.inspect(|cx| {
            note.model(cx, |model| {
                (
                    model.holding(),
                    model.seat().map(|seat| seat.range()),
                    model.selection().map(|selection| selection.range()),
                    model.drawn_selection(),
                )
            })
        });
        assert!(holding, "{case}: the model holds");
        assert_eq!(seat, seat_before, "{case}: no block opened or closed");
        let selection = selection.expect("a selection");
        let less: Vec<Range<usize>> = match &seat {
            Some(seat) => [
                selection.start..selection.end.min(seat.start),
                selection.start.max(seat.end)..selection.end,
            ]
            .into_iter()
            .filter(|range| range.start < range.end)
            .collect(),
            None => vec![selection],
        };
        assert_eq!(
            shown, less,
            "{case}: the Reader shows the selection less the seat"
        );
    };
    // R2: a press, its move and its release quicker than a frame (one dispatch, no paint
    // between) select as a slow drag does: the window's listeners are part of every paint.
    // In the open text:
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let spot = |shell: &mut Shell, at: usize| {
        shell.inspect(|cx| {
            let bounds = note.bounds_at(at, cx).expect("in the open block");
            gpui::point(bounds.left(), bounds.center().y)
        })
    };
    let (from, to) = (spot(shell, 3), spot(shell, 9));
    mouse_batch(shell, Left, &[(Down, from), (Move, to), (Up, to)]);
    assert_eq!(
        selection(shell),
        (3..9, false),
        "R2: a quick drag in the open text"
    );
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        format!("{}Q{}", &DRAG_NOTE[..3], &DRAG_NOTE[9..]),
        "R2: and a letter replaces it"
    );
    shell.press("ctrl-z");
    // From a drawn word to another drawn block: the press opens its block, and the move and the
    // release read the frame on screen (drawn rows), not yet drawn again.
    pair.reset(
        shell,
        Which::Note,
        DRAG_NOTE,
        DRAG_NOTE.len()..DRAG_NOTE.len(),
        false,
    );
    let word = drawn(shell, "Ash and elm");
    let from = gpui::point(word.left() + px(30.0), word.center().y);
    let oats = drawn(shell, "Oats from the mill");
    let to = gpui::point(oats.left() + px(20.0), oats.center().y);
    let anchor = under(shell, from);
    // The head is the byte under the release on the frame before it: nothing opened during the
    // hold.
    let head = under(shell, to);
    mouse_batch(shell, Left, &[(Down, from), (Move, to), (Up, to)]);
    assert_eq!(
        selection(shell),
        ended(shell, anchor, head),
        "R2: a quick drag from a drawn word"
    );
    // A right press in the open text opens the editor menu at the pressed byte.
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let at = spot(shell, 6);
    mouse_batch(shell, Right, &[(Down, at), (Up, at)]);
    shell.expect_unclipped("Paste");
    shell.expect_unclipped("Select all");
    assert_eq!(
        pair.note_selection(shell),
        6..6,
        "the menu is for the pressed byte"
    );
    shell.press("escape");
    // A press in the open text brings the keyboard back from another control.
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    shell.update(|_, window, cx| pair.plain.focus(window, cx));
    let at = spot(shell, 3);
    shell.click_at(at);
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        format!("AshQ{}", &DRAG_NOTE[3..]),
        "the press gave the note the keyboard"
    );
    assert_eq!(
        pair.state(shell, Which::Plain).0,
        DRAG_NOTE,
        "and the plain editor kept its words"
    );
    pair.reset(
        shell,
        Which::Note,
        DRAG_NOTE,
        DRAG_NOTE.len()..DRAG_NOTE.len(),
        false,
    );
    // D1: from a drawn word in the first paragraph, over the list, into the table.
    let word = drawn(shell, "Ash and elm");
    let start = gpui::point(word.left() + px(30.0), word.center().y);
    let anchor = under(shell, start);
    assert!((1..6).contains(&anchor), "the pressed character: {anchor}");
    let seat_before = seat(shell);
    shell.mouse(Down, start, none);
    assert_eq!(seat(shell), seat_before, "a press opens nothing");
    let oats = drawn(shell, "Oats from the mill");
    let over = gpui::point(oats.left() + px(20.0), oats.center().y);
    // The head is the byte under the pointer on the frame on screen: the same frame as before
    // the press, as nothing opens while the button is held.
    let head = under(shell, over);
    shell.mouse(Move, over, none);
    assert_eq!(
        selection(shell),
        (anchor..head, false),
        "D1: anchor to the pointer"
    );
    let oats_at = DRAG_NOTE.find("Oats").unwrap();
    assert!(
        (oats_at..oats_at + 9).contains(&head),
        "the head in the list: {head}"
    );
    holds(shell, seat_before.clone(), "D1");
    // On through the table into the code block.
    let code = drawn(shell, "let toll = 3;");
    let into = gpui::point(code.left() + px(20.0), code.center().y);
    let head = under(shell, into);
    shell.mouse(Move, into, none);
    let toll = DRAG_NOTE.find("let toll").unwrap();
    assert_eq!(
        selection(shell),
        (anchor..head, false),
        "D1: into the code block"
    );
    assert!(
        (toll..toll + 13).contains(&head),
        "the head in the code: {head}"
    );
    holds(shell, seat_before.clone(), "D1, into the code");
    // A selection across four blocks, held: the Reader tints the drawn rows; the open block (the
    // last line) stays source.
    shell.capture("note-editor__01-drag-across-blocks__1200x800");
    // Quiet frames with the button held and the pointer at rest: nothing is worked out again.
    let pointed = super::POINTED.get();
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.notify());
        shell.settle();
    }
    assert_eq!(
        super::POINTED.get(),
        pointed,
        "a frame with the pointer at rest reads no point"
    );
    assert_eq!(selection(shell), (anchor..head, false), "and moves nothing");
    // D2: back into the list: the selection gets smaller, and the Reader shows less.
    let back = gpui::point(oats.left() + px(8.0), oats.center().y);
    let head = under(shell, back);
    shell.mouse(Move, back, none);
    assert_eq!(selection(shell), (anchor..head, false), "D2: smaller");
    assert!(
        (oats_at..oats_at + 4).contains(&head),
        "in the list: {head}"
    );
    holds(shell, seat_before.clone(), "D2");
    // D3: the pointer outside the text. Left of the column on the code block's row: that row's
    // start; right of it: its end; above the first row: the note's start; below the last row,
    // over the plain editor under the note: the note's end; the drag goes on through all.
    // The column's view (the target "Note editor" can be the open block's text area).
    let frame = shell.inspect(|cx| note.scroll(cx).bounds());
    let code = drawn(shell, "let toll = 3;");
    let left = gpui::point(frame.left() - px(30.0), code.center().y);
    let head = under(shell, left);
    shell.mouse(Move, left, none);
    assert_eq!(head, toll, "left of the column: the row's start");
    assert_eq!(selection(shell), (anchor..head, false), "D3: left");
    let right = gpui::point(frame.right() + px(30.0), code.center().y);
    let head = under(shell, right);
    shell.mouse(Move, right, none);
    assert_eq!(
        head,
        toll + "let toll = 3;".len(),
        "right of it: the row's end"
    );
    assert_eq!(selection(shell), (anchor..head, false), "D3: right");
    let above = gpui::point(frame.center().x, frame.top() - px(20.0));
    let head = under(shell, above);
    shell.mouse(Move, above, none);
    assert_eq!(head, 0, "above the first row: the note's start");
    assert_eq!(selection(shell), (0..anchor, true), "D3: above, reversed");
    let plain = shell.expect_bounds("Plain editor", "the plain editor");
    let below = gpui::point(plain.center().x, plain.top() + px(40.0));
    let head = under(shell, below);
    shell.mouse(Move, below, none);
    assert_eq!(head, DRAG_NOTE.len(), "below the last row: the note's end");
    holds(shell, seat_before, "D3");
    shell.mouse(Up, below, none);
    assert_eq!(
        selection(shell),
        (anchor..DRAG_NOTE.len(), false),
        "D3: the release over another part of the window ends the drag there"
    );
    assert!(
        seat(shell).is_some_and(|open| open.start <= anchor && open.end >= DRAG_NOTE.len() - 1),
        "at the release the blocks the selection touches open: {:?}",
        seat(shell)
    );
    // D7: Ctrl+C in source mode copies the complete Markdown of the selection.
    // Back in the formatted view, a letter replaces it in one Undo step.
    shell.press("ctrl-e ctrl-c");
    let copied = shell.clipboard_text();
    assert_eq!(
        copied.as_deref(),
        Some(&DRAG_NOTE[anchor..]),
        "D7: the source is copied"
    );
    shell.press("ctrl-e");
    shell.type_text("Z");
    assert_eq!(
        pair.note_text(shell),
        format!("{}Z", &DRAG_NOTE[..anchor]),
        "D7: a letter replaces the selection"
    );
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(shell), DRAG_NOTE, "D7: one Undo step");
    // D6: Shift+press then a drag: the anchor stays, the head follows the pointer.
    pair.reset_note_at(shell, DRAG_NOTE, 3);
    let end = drawn(shell, "The end of the road");
    let shifted = gpui::point(end.left() + px(10.0), end.center().y);
    let head = under(shell, shifted);
    shell.click_at_with(shifted, gpui::Modifiers::shift());
    assert_eq!(
        selection(shell),
        (3..head, false),
        "D6: Shift+press extends, at its release"
    );
    // Shift+press then a drag: the anchor stays, and the head follows the pointer.
    pair.reset_note_at(shell, DRAG_NOTE, 3);
    shell.mouse(Down, shifted, gpui::Modifiers::shift());
    assert_eq!(
        selection(shell),
        (3..3, false),
        "D6: nothing before the release"
    );
    let oats = drawn(shell, "Oats from the mill");
    let over = gpui::point(oats.left() + px(8.0), oats.center().y);
    let head = under(shell, over);
    shell.mouse(Move, over, gpui::Modifiers::shift());
    shell.mouse(Up, over, gpui::Modifiers::shift());
    assert_eq!(
        selection(shell),
        ended(shell, 3, head),
        "D6: and a drag goes on from the anchor"
    );
    // D7: an arrow collapses it.
    shell.press("left");
    assert_eq!(
        selection(shell),
        (3..3, false),
        "D7: Left collapses to the start"
    );
    // R5: Shift+press on a control then a drag: the anchor is the selection's, as on words.
    for (name, control) in [("task box", DRAG_TASK), ("link", "ferry")] {
        pair.reset_note_at(shell, DRAG_NOTE, 0);
        let at = shell.expect_bounds(control, "the control").center();
        shell.mouse(Down, at, gpui::Modifiers::shift());
        let end = drawn(shell, "The end of the road");
        let to = gpui::point(end.left() + px(10.0), end.center().y);
        shell.mouse(Move, to, gpui::Modifiers::shift());
        shell.mouse(Up, to, gpui::Modifiers::shift());
        let (range, _) = selection(shell);
        assert_eq!(
            range.start, 0,
            "R5: Shift+press on a {name} keeps the anchor"
        );
        shell.type_text("Q");
        assert_eq!(
            pair.note_text(shell),
            format!("Q{}", &DRAG_NOTE[range.end..]),
            "R5: and the letter replaces from it ({name})"
        );
        shell.press("ctrl-z");
    }
    // D5: a press on a task box that moves past the slop is a drag: it selects, and the box does
    // not change. A press and release with no move ticks it (A1).
    pair.reset_note_at(shell, DRAG_NOTE, 0);
    let task = shell.expect_bounds(DRAG_TASK, "the open task box");
    // The box is drawn before its words: a drag from it starts at its words.
    let anchor = DRAG_NOTE.find("Pay the").expect("the task's words");
    shell.mouse(Down, task.center(), none);
    let slop = gpui::point(task.center().x + px(2.0), task.center().y);
    shell.mouse(Move, slop, none);
    assert_eq!(
        selection(shell),
        (0..0, false),
        "D5: within the slop, a press"
    );
    let end = drawn(shell, "The end of the road");
    let away = gpui::point(end.left() + px(10.0), end.center().y);
    let head = under(shell, away);
    shell.mouse(Move, away, none);
    shell.mouse(Up, away, none);
    assert_eq!(
        selection(shell),
        ended(shell, anchor, head),
        "D5: a drag from the box selects"
    );
    // D5: a press on a link that moves past the slop selects (the World reader's case checks
    // that its note link is not followed).
    pair.reset(
        shell,
        Which::Note,
        DRAG_NOTE,
        DRAG_NOTE.len()..DRAG_NOTE.len(),
        false,
    );
    let link = shell.expect_bounds("ferry", "the drawn link");
    let anchor = under(shell, link.center());
    shell.mouse(Down, link.center(), none);
    let word = drawn(shell, "Ash and elm");
    let to = gpui::point(word.left() + px(4.0), word.center().y);
    let head = under(shell, to);
    shell.mouse(Move, to, none);
    shell.mouse(Up, to, none);
    assert_eq!(
        selection(shell),
        ended(shell, anchor, head),
        "D5: a drag from a link selects, the link whole"
    );
    // D8: a load or a keyboard edit in the middle of a drag ends it.
    let mut start = None;
    for (load, message) in [
        (true, "D8: a load ends the drag"),
        (false, "D8: an edit ends the drag"),
    ] {
        pair.reset_note_at(shell, DRAG_NOTE, toll);
        let start = *start.get_or_insert_with(|| {
            let word = drawn(shell, "Ash and elm");
            gpui::point(word.left() + px(30.0), word.center().y)
        });
        shell.mouse(Down, start, none);
        let oats = drawn(shell, "Oats from the mill");
        shell.mouse(
            Move,
            gpui::point(oats.left() + px(20.0), oats.center().y),
            none,
        );
        if load {
            let loaded = DRAG_NOTE.replacen("Ash", "Fir", 1);
            pair.other_words(shell, &loaded);
        } else {
            shell.type_text("Q");
        }
        let after = pair.state(shell, Which::Note);
        let end = drawn(shell, "The end of the road");
        shell.mouse(
            Move,
            gpui::point(end.left() + px(10.0), end.center().y),
            none,
        );
        shell.mouse(Up, end.center(), none);
        assert_eq!(pair.state(shell, Which::Note), after, "{message}");
    }
    held_controls(shell, &pair);
    // D4: with the button held below the column, the column scrolls toward the pointer and the
    // head follows; the release stops it.
    let pair = show(shell, NOTE);
    let note = pair.note.clone();
    let word = drawn(shell, "The Ashford Road");
    let start = gpui::point(word.left() + px(10.0), word.center().y);
    shell.mouse(Down, start, none);
    let column = shell.inspect(|cx| note.scroll(cx).bounds());
    let below = gpui::point(column.center().x, column.bottom() + px(30.0));
    shell.mouse(Move, below, none);
    let held = pair.note_selection(shell);
    let offset = |shell: &mut Shell| shell.inspect(|cx| note.scroll(cx).offset().y);
    let top = offset(shell);
    shell.wait(std::time::Duration::from_millis(100));
    let scrolled = offset(shell);
    assert!(
        scrolled < top,
        "D4: the column scrolled toward the pointer: {top:?} to {scrolled:?}"
    );
    let now = pair.note_selection(shell);
    assert!(
        now.start == held.start && now.end > held.end,
        "D4: the head followed: {held:?} to {now:?}"
    );
    shell.mouse(Up, below, none);
    let released = offset(shell);
    shell.wait(std::time::Duration::from_millis(300));
    assert_eq!(offset(shell), released, "D4: the release stops the scroll");
    // D1 through a block the caller manages (World's Splat data): it opens whole.
    MANAGED.with(|kept| kept.set(Some(managed)));
    let words = "Before the data.\n\n> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14\n\nAfter the data.\n\nLast line.\n";
    let pair = show(shell, words);
    pair.reset(shell, Which::Note, words, words.len()..words.len(), false);
    let note = pair.note.clone();
    let under =
        |shell: &mut Shell, position: gpui::Point<gpui::Pixels>| stop_under(shell, &note, position);
    let before = drawn(shell, "Before the data");
    let start = gpui::point(before.left() + px(10.0), before.center().y);
    let anchor = under(shell, start);
    shell.mouse(Down, start, none);
    let after = drawn(shell, "After the data");
    let over = gpui::point(after.left() + px(10.0), after.center().y);
    // Nothing opens during the hold: the head is the byte under the pointer on this frame.
    let head = under(shell, over);
    shell.mouse(Move, over, none);
    assert!(
        head >= words.find("After").unwrap(),
        "the head in the block after: {head}"
    );
    shell.mouse(Up, over, none);
    assert_eq!(
        pair.state(shell, Which::Note),
        (words.to_owned(), anchor..head, false),
        "D1: through the managed block"
    );
    let block = words.find("> [!note]").unwrap()..words.find("\n\nAfter").unwrap();
    let seat = shell.inspect(|cx| note.model(cx, |model| model.seat().map(|seat| seat.range())));
    assert!(
        seat.as_ref()
            .is_some_and(|seat| seat.start <= block.start && seat.end >= block.end),
        "the managed block opens whole: {seat:?}"
    );
    MANAGED.with(|kept| kept.set(None));
}

/// D1, D2 and D4 on a page's note editor (`note`), in its host's scroll: a press on the drawn
/// words `from` and a drag onto the drawn words `to` (a later block) select from the pressed
/// character to the one under the pointer, and no block opens while the button is held; back
/// over `from`'s block, the selection is smaller; held below the host's column, the column
/// scrolls toward the pointer and the head follows (the note must be taller than its column);
/// the release stops it and opens the blocks the selection touches. Each head is the byte under
/// the pointer on the frame on screen, which the hold does not change, read from the caret stops
/// (`stop_under`). Words come from `words`, the note's words.
pub(crate) fn page_drag(shell: &mut Shell, note: &NoteHandle, words: &str, from: &str, to: &str) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let under =
        |shell: &mut Shell, position: gpui::Point<gpui::Pixels>| stop_under(shell, note, position);
    let read = |shell: &mut Shell| {
        shell.inspect(|cx| {
            let read = note.read(cx);
            let seat = note.model(cx, |model| model.seat().map(|seat| seat.range()));
            (read.words.to_string(), read.selection, read.reversed, seat)
        })
    };
    let column = shell.inspect(|cx| note.scroll(cx).bounds());
    // The words drawn in this editor's column (World and Lookup can show one note).
    let drawn = |shell: &mut Shell, words: &str| {
        shell
            .unique_text(|drawn, bounds| drawn.contains(words) && column.contains(&bounds.center()))
            .map(|(_, bounds)| bounds)
            .unwrap_or_else(|| panic!("{words:?} is drawn in the column {column:?}"))
    };
    let geometry = |shell: &mut Shell| {
        shell.inspect(|cx| {
            let rows = note
                .drawn_rows(cx)
                .into_iter()
                .map(|r| (r.top, r.bottom, r.stops))
                .collect::<Vec<_>>();
            (note.model(cx, |m| m.seat()), rows, note.drawn_stops(cx))
        })
    };
    let start = drawn(shell, from);
    let start = gpui::point(start.left() + px(4.0), start.center().y);
    let anchor = under(shell, start);
    let initial = read(shell);
    let original_offset = shell.inspect(|cx| note.scroll(cx).offset());
    let over = drawn(shell, to);
    let over = gpui::point(over.left() + px(10.0), over.center().y);
    {
        // A press on the host's scroll bar keeps the caret and scrolls: the thumb at the top,
        // a press on the track below it.
        shell.update(|_, window, cx| {
            note.scroll(cx).set_offset(gpui::point(px(0.), px(0.)));
            window.refresh();
        });
        let (at_start, max, viewport) = shell.inspect(|cx| {
            let scroll = note.scroll(cx);
            (scroll.offset(), scroll.max_offset().y, scroll.bounds())
        });
        assert!(max > px(0.), "the track must be active");
        let p = gpui::point(viewport.right() - px(4.), viewport.bottom() - px(5.));
        shell.update(move |_, window, cx| {
            window.dispatch_event(pointer::hover(p), cx);
        });
        shell.mouse(Down, p, none);
        shell.mouse(Up, p, none);
        let after = shell.inspect(|cx| note.scroll(cx).offset());
        let selected = read(shell).1;
        assert_eq!(
            selected, initial.1,
            "a press on the scroll bar keeps the caret"
        );
        assert_ne!(after, at_start, "a press on the track scrolls");
        shell.update(|_, window, cx| {
            note.scroll(cx).set_offset(original_offset);
            window.refresh();
        });
    }
    let expected = stop_under(shell, note, start)..stop_under(shell, note, over);
    for fast in [false, true] {
        let parts = [Burst::Down(start, 1), Burst::Move(over), Burst::Up(over, 1)];
        if fast {
            shell.pointer_batch(parts.into_iter().flat_map(Burst::batched).collect());
        } else {
            for part in parts {
                shell.pointer_batch(part.batched());
            }
        }
        assert_eq!(read(shell).1, expected, "host release, fast={fast}");
        shell.type_text("Q");
        let after = format!("{}Q{}", &words[..expected.start], &words[expected.end..]);
        assert_eq!(read(shell).0, after, "host replacement, fast={fast}");
        shell.press("ctrl-z");
        assert_eq!(read(shell).0, words);
        let range = initial.1.clone();
        let reversed = initial.2;
        shell.update(|_, window, cx| {
            note.select_with_direction(range, reversed, window, cx);
            note.scroll(cx).set_offset(original_offset);
            window.refresh();
        });
    }
    let seat_before = read(shell).3;
    let previous = geometry(shell);
    shell.mouse(Down, start, none);
    assert_eq!(geometry(shell), previous, "host geometry after press");
    let over = drawn(shell, to);
    let over = gpui::point(over.left() + px(10.0), over.center().y);
    let head = stop_under(shell, note, over);
    shell.mouse(Move, over, none);
    assert_eq!(
        geometry(shell),
        previous,
        "host geometry during forward drag"
    );
    let (now, selection, reversed, seat) = read(shell);
    assert_eq!(now, words, "a drag changes no word");
    assert_eq!(
        (selection, reversed),
        (anchor..head, false),
        "D1: to the pointer"
    );
    let block = words.find(to).expect("the later words");
    assert!(
        head >= block,
        "D1: the head in the later block: {head} for {block}"
    );
    assert_eq!(
        seat, seat_before,
        "D1: no block opens while the button is held"
    );
    // D2: back onto the first block's words: smaller.
    let back = gpui::point(start.x + px(12.0), start.y);
    let head = stop_under(shell, note, back);
    shell.mouse(Move, back, none);
    assert_eq!(
        geometry(shell),
        previous,
        "host geometry during reverse drag"
    );
    let (_, selection, reversed, seat) = read(shell);
    assert_eq!((selection, reversed), (anchor..head, false), "D2: smaller");
    assert_eq!(seat, seat_before, "D2: still no block opens");
    // D4: held below the column, the column scrolls toward the pointer and the head follows.
    let below = gpui::point(back.x, column.bottom() + px(30.0));
    shell.mouse(Move, below, none);
    let offset = |shell: &mut Shell| shell.inspect(|cx| note.scroll(cx).offset().y);
    let (top, held) = (offset(shell), read(shell).1);
    shell.wait(std::time::Duration::from_millis(100));
    let (scrolled, now) = (offset(shell), read(shell).1);
    assert!(
        scrolled < top,
        "D4: the column scrolled: {top:?} to {scrolled:?}"
    );
    assert!(
        now.start == held.start && now.end > held.end,
        "D4: the head followed: {held:?} to {now:?}"
    );
    shell.mouse(Up, below, none);
    let released = offset(shell);
    let (_, selection, _, seat) = read(shell);
    assert!(
        seat.as_ref()
            .is_some_and(|seat| seat.start <= selection.start && seat.end >= selection.end),
        "D1: at the release the blocks the selection touches are source: {seat:?} for {selection:?}"
    );
    shell.wait(std::time::Duration::from_millis(300));
    assert_eq!(offset(shell), released, "D4: the release stops the scroll");
    // From the first byte shown to the note's end, held past the column's bottom until the
    // column reaches it; a letter replaces it all, and Ctrl+Z gives it back.
    let first = {
        shell.update(|_, window, cx| {
            let first = note.window(cx).start;
            note.set_caret(first, window, cx);
            first
        })
    };
    let at = {
        shell.inspect(|cx| {
            let bounds = note.bounds_at(first, cx).expect("the first byte shown");
            gpui::point(bounds.left(), bounds.center().y)
        })
    };
    shell.mouse(Down, at, none);
    let past = gpui::point(column.center().x, column.bottom() + px(90.0));
    shell.mouse(Move, past, none);
    for _ in 0..180 {
        if read(shell).1.end == words.len() {
            break;
        }
        shell.wait(std::time::Duration::from_millis(20));
    }
    shell.mouse(Up, past, none);
    assert_eq!(read(shell).1, first..words.len(), "D4: to the note's end");
    shell.type_text("Q");
    assert_eq!(
        read(shell).0,
        format!("{}Q", &words[..first]),
        "a letter replaces it"
    );
    shell.press("ctrl-z");
    assert_eq!(read(shell).0, words, "Ctrl+Z gives it back");
}

/// The byte under `at` on the frame on screen, read from its caret stops alone
/// (`NoteHandle::drawn_stops`), never from the editor's own answer for a point: the row nearest
/// `at`; on a drawn row, its stop nearest `at` (of two as near, the first); on a row of the open
/// block, the library text area's rule: the first stop at or right of `at`, or the one before
/// it when that is nearer (a tie goes before), and past the row's last letter its end. The
/// expected byte of every pointer test comes from here.
pub(crate) fn stop_under(
    shell: &mut Shell,
    note: &NoteHandle,
    at: gpui::Point<gpui::Pixels>,
) -> usize {
    let (stops, seat, open_line) = shell.inspect(|cx| {
        (
            note.drawn_stops(cx),
            note.model(cx, |model| model.seat().map(|seat| seat.range())),
            note.input(cx).read(cx).line_height(),
        )
    });
    // The open block's bytes, its end too (the row after its last line break is its own).
    let in_seat = |byte: usize| {
        seat.as_ref()
            .is_some_and(|seat| seat.start <= byte && byte <= seat.end)
    };
    // Each stop's row: from its top, as tall as a line of its text (the open block's own).
    let height = |byte: usize| match open_line {
        Some(line) if in_seat(byte) => line,
        _ => Type::Prose.line_px(),
    };
    let first = stops
        .iter()
        .map(|stop| stop.2)
        .fold(px(f32::MAX), |a, b| a.min(b));
    let last = stops
        .iter()
        .map(|stop| stop.2 + height(stop.0))
        .fold(px(f32::MIN), |a, b| a.max(b));
    // Above the first row: the start of what is shown; below the last: the note's end.
    if at.y < first {
        return stops
            .iter()
            .map(|stop| stop.0)
            .min()
            .expect("a caret stop on the frame");
    }
    if at.y >= last {
        return stops
            .iter()
            .map(|stop| stop.0)
            .max()
            .expect("a caret stop on the frame");
    }
    let row_gap = |stop: &&(usize, gpui::Pixels, gpui::Pixels, RowName)| {
        let (top, bottom) = (stop.2, stop.2 + height(stop.0));
        if at.y < top {
            f32::from(top - at.y)
        } else if at.y >= bottom {
            f32::from(at.y - bottom) + 0.25
        } else {
            0.0
        }
    };
    let nearest = stops
        .iter()
        .map(|stop| row_gap(&stop))
        .fold(f32::MAX, f32::min);
    let mut row: Vec<_> = stops
        .iter()
        .filter(|stop| row_gap(stop) <= nearest + 0.01)
        .collect();
    // On one row: the stops at the nearest row's top.
    let top = row
        .iter()
        .map(|stop| stop.2)
        .fold(px(f32::MAX), |a, b| a.min(b));
    row.retain(|stop| (stop.2 - top).abs() < px(0.5));
    let open = seat.is_some() && row.iter().all(|stop| in_seat(stop.0));
    if !open {
        return row
            .iter()
            .min_by(|a, b| f32::from((a.1 - at.x).abs()).total_cmp(&f32::from((b.1 - at.x).abs())))
            .map(|stop| stop.0)
            .expect("a caret stop on the frame");
    }
    // The open block's row: its end (its last byte: a soft wrap's stop at the row's end can be
    // measured on the next row), and its letters' places left to right.
    row.sort_by_key(|stop| stop.0);
    let (end, letters) = row.split_last().expect("a caret stop on the frame");
    let mut letters: Vec<_> = letters.iter().filter(|stop| stop.0 < end.0).collect();
    letters.sort_by(|a, b| f32::from(a.1).total_cmp(&f32::from(b.1)));
    let (mut before, mut before_x) = match letters.first() {
        Some(first) => (first.0, first.1),
        None => return end.0,
    };
    for stop in &letters {
        if stop.1 >= at.x {
            return if stop.1 - at.x < at.x - before_x {
                stop.0
            } else {
                before
            };
        }
        (before, before_x) = (stop.0, stop.1);
    }
    // A row of one byte: its end past the letter's middle.
    if end.0 - letters[0].0 == 1 && letters.len() == 1 {
        return if at.x - letters[0].1 > (end.1 - letters[0].1) / 2.0 {
            end.0
        } else {
            letters[0].0
        };
    }
    end.0
}

fn mouse_batch(
    shell: &mut Shell,
    button: gpui::MouseButton,
    parts: &[(crate::gui::harness::MouseInput, gpui::Point<gpui::Pixels>)],
) {
    let events = parts
        .iter()
        .map(|(part, at)| part.event(*at, gpui::Modifiers::default(), button))
        .collect();
    shell.pointer_batch(events);
}

fn drawn(shell: &mut Shell, words: &str) -> gpui::Bounds<gpui::Pixels> {
    shell
        .text_bounds(|drawn| drawn.contains(words))
        .unwrap_or_else(|| panic!("{words:?} is drawn"))
}

#[test]
fn moves_between_blocks_keep_the_row_before_the_next_frame() {
    use gpui_component::input::{MoveToEnd, MoveUp};
    let mut shell = Shell::new("note-editor-quick-moves", Seed::Empty);
    let short = "# Alder\nReeds bent across the whole ford.\n# Fir";
    // Issue 982: the same at the end of a long note, whose rows there are not placed before
    // the caret goes there.
    let long = format!(
        "{}{short}",
        (0..300)
            .map(|n| format!("Filler {n}.\n\n"))
            .collect::<String>()
    );
    for words in [short, long.as_str()] {
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, 0);
        // A painted heading starts after the fold column. Up follows its
        // on-screen x to the nearest stop in the paragraph.
        shell.press("ctrl-end");
        let x = shell.inspect(|cx| pair.note.drawn_caret(cx).unwrap().left());
        let y = drawn(&mut shell, "Reeds bent").center().y;
        let at = stop_under(&mut shell, &pair.note, gpui::point(x, y));
        let mut expected = words.to_owned();
        expected.insert(at, 'Q');
        shell.press("up");
        shell.type_text("Q");
        assert_eq!(
            pair.note_text(&mut shell),
            expected,
            "Up follows the painted heading"
        );
        pair.reset_note_at(&mut shell, words, 0);
        shell.update(|_, window, cx| {
            let input = pair.note.input(cx);
            move_then_type(&input, "Q", window, cx, |focus, window, cx| {
                focus.dispatch_action(&MoveToEnd, window, cx);
                assert_eq!(pair.note.caret(cx), words.len());
                focus.dispatch_action(&MoveUp, window, cx);
            });
        });
        // Before paint the model uses the visible character column of "Fir".
        assert_eq!(
            pair.note_text(&mut shell),
            words.replace("Reeds", "ReeQds"),
            "the unpainted heading keeps column three on the adjacent row"
        );
    }
    empty_list_items_open_at_their_words(&mut shell);
}

fn empty_list_items_open_at_their_words(shell: &mut Shell) {
    use gpui_component::input::MoveDown;

    let words = "- Alpha\n- \n - \n-\n- Omega";
    let pair = show(shell, words);
    let alpha = words.find("Alpha").unwrap();
    let omega = words.find("Omega").unwrap();
    let [spaced, indented, bare] = [8..10, 11..14, 15..16];
    let empty = [&spaced, &indented, &bare];
    let check_placement = |shell: &mut Shell, at: usize, action: &str| {
        assert_eq!(
            pair.note_selection(shell),
            at..at,
            "{action} lands after the empty item's marker"
        );
        assert!(pair.open_text(shell).is_empty(), "the mark stays drawn");
    };
    for (from, key, items) in [
        (alpha, "down", empty),
        (omega, "up", [&bare, &indented, &spaced]),
    ] {
        pair.reset_note_at(shell, words, from);
        for item in items {
            shell.press(key);
            check_placement(shell, item.end, key);
        }
    }

    pair.reset_note_at(shell, words, alpha);
    let note = pair.note.clone();
    let rapid = shell.update(move |_, window, cx| {
        let focus = note.input(cx).read(cx).focus_handle(cx);
        focus.dispatch_action(&MoveDown, window, cx);
        focus.dispatch_action(&MoveDown, window, cx);
        note.caret(cx)
    });
    assert_eq!(
        rapid, indented.end,
        "a second Down before the next frame lands after the marker too"
    );

    for item in empty {
        pair.reset_note_at(shell, words, alpha);
        let start = item.start;
        let mark = shell.inspect(|cx| {
            pair.note
                .drawn_marks(cx)
                .into_iter()
                .find(|(_, at)| *at == start)
                .expect("the empty item draws a marker")
                .0
        });
        shell.click_at(mark.center());
        check_placement(shell, item.end, "click");
        let left = shell.inspect(|cx| pair.note.input(cx).read(cx).input_bounds().left());
        assert_eq!(left, mark.right(), "typing starts where the mark ends");
    }
    assert_eq!(pair.note_text(shell), words, "moves write nothing");
    shell.type_text("Q");
    let typed = words.replace("\n-\n", "\n- Q\n");
    assert_eq!(
        pair.note_text(shell),
        typed,
        "the first letter adds the missing separator"
    );
    for (key, expected) in [("ctrl-z", words), ("ctrl-y", typed.as_str())] {
        shell.press(key);
        assert_eq!(pair.note_text(shell), expected, "{key} edits both");
    }
    shell.press("home");
    assert_eq!(
        pair.note_selection(shell),
        bare.start..bare.start,
        "Home still reaches the raw marker"
    );

    pair.reset_note_at(shell, "", 0);
    shell.type_text("-");
    shell.type_text("Q");
    assert_eq!(
        pair.note_text(shell),
        "-Q",
        "typing a dash and a letter in place preserves both as typed"
    );
}

#[test]
fn a_hard_line_has_the_same_row_before_the_next_frame() {
    use gpui_component::input::{MoveDown, MoveHome, MoveLeft, MoveRight, MoveUp};
    let mut shell = Shell::new("note-before-paint-hard-lines", Seed::Empty);
    let words = "wood\nreed\nfern\nleaf";
    let pair = show(&mut shell, words);
    let mut errors = Vec::new();
    for (start, first) in [
        (4, "right"),
        (5, "left"),
        (9, "right"),
        (10, "left"),
        (8, "home"),
        (13, "home"),
    ] {
        for key in ["down", "up"] {
            pair.reset_note_at(&mut shell, words, start);
            shell.press(first);
            shell.press(key);
            shell.type_text("Q");
            let settled = pair.note_text(&mut shell);
            pair.reset_note_at(&mut shell, words, start);
            shell.update(|_, window, cx| {
                let input = pair.note.input(cx);
                move_then_type(&input, "Q", window, cx, |focus, window, cx| {
                    match first {
                        "right" => focus.dispatch_action(&MoveRight, window, cx),
                        "left" => focus.dispatch_action(&MoveLeft, window, cx),
                        _ => focus.dispatch_action(&MoveHome, window, cx),
                    }
                    let from = match first {
                        "right" => start + 1,
                        "left" => start - 1,
                        _ => words[..start].rfind('\n').map_or(0, |at| at + 1),
                    };
                    assert_eq!(
                        input.read(cx).selected_range(),
                        from..from,
                        "the first key moved"
                    );
                    if key == "down" {
                        focus.dispatch_action(&MoveDown, window, cx);
                    } else {
                        focus.dispatch_action(&MoveUp, window, cx);
                    }
                });
            });
            let rapid = pair.note_text(&mut shell);
            if rapid != settled {
                errors.push((start, first, key, rapid, settled));
            }
        }
    }
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn a_move_uses_a_hard_line_added_before_the_next_frame() {
    use gpui_component::input::MoveUp;
    let mut shell = Shell::new("note-before-paint-new-lines", Seed::Empty);
    let old = "Alder.";
    let fresh = "reed\nreed\nreed\nreed";
    let pair = show(&mut shell, old);
    let walk_words = "alder maple\nriver stone\nmossy lantern";
    random_walk(
        &pair,
        &mut shell,
        walk_words,
        11,
        &[Walk::Twice("down", "Q")],
    )
    .expect("one move plus a letter, with no earlier check to mask its failure");
    for target in ["ü\t藍q", "é"] {
        let text = format!("{target}\nΩ\t界s");
        let head = text.find('s').unwrap();
        let expected = target.find('q').unwrap_or(target.len());
        pair.reset_note_at(&mut shell, old, 2);
        let now = pair.write(|TestDraft { words, versions }| {
            versions.own(words, &text, Some((head..head, false)));
        });
        shell.update(|_, window, cx| {
            pair.note.follow(&now, window, cx);
            pair.note
                .input(cx)
                .read(cx)
                .focus_handle(cx)
                .dispatch_action(&MoveUp, window, cx);
            assert_eq!(pair.note.caret(cx), expected);
        });
    }
    let mut errors = Vec::new();
    for column in [0, 2, 4] {
        let at = fresh.rfind('\n').unwrap() + 1 + column;
        pair.reset_note_at(&mut shell, old, 2);
        pair.own(&mut shell, fresh, at);
        shell.press("up");
        shell.type_text("Q");
        let settled = pair.note_text(&mut shell);
        pair.reset_note_at(&mut shell, old, 2);
        let now = pair.write(|TestDraft { words, versions }| {
            versions.own(words, fresh, Some((at..at, false)));
        });
        shell.update(|_, window, cx| {
            pair.note.follow(&now, window, cx);
            assert_eq!(pair.note.caret(cx), at);
            let input = pair.note.input(cx);
            move_then_type(&input, "Q", window, cx, |focus, window, cx| {
                focus.dispatch_action(&MoveUp, window, cx);
            });
        });
        let rapid = pair.note_text(&mut shell);
        if rapid != settled {
            errors.push((column, rapid, settled));
        }
    }
    assert!(
        errors.is_empty(),
        "a move before the next frame lands where the settled move does: {errors:#?}"
    );
}

/// K2 and K5: the same keys give the same words and selection as the plain source editor.
#[test]
fn the_same_keys_give_the_same_result_as_the_plain_editor() {
    use Step::{Insert, Keys, Type};
    let mut shell = editor_shell("gpui-note-editor-keys");
    let pair = show_source(&mut shell, NOTE);
    // Across every block edge, on both forms of the fixture (no last newline too): Left and Right, Backspace at a start and Delete at an end, the Shift and word forms.
    for form in forms() {
        let form = form.as_str();
        let segments = segments(form);
        // An item's words start is an edge too: there the open item shows no mark, and a key
        // widens by the mark first.
        let words_starts = segments
            .iter()
            .filter_map(|segment| segment.mark.as_ref().map(|mark| (mark.end, mark.end)));
        let edges = segments
            .windows(2)
            .map(|pair_of| (pair_of[0].text.end, pair_of[1].text.start))
            .chain(words_starts);
        for (end, start) in edges {
            let scripts: [(usize, &[Step]); 12] = [
                (start, &[Keys("left"), Keys("right"), Keys("right")]),
                (end, &[Keys("right"), Keys("left"), Keys("left")]),
                (start, &[Keys("backspace")]),
                (end, &[Keys("delete")]),
                (
                    start,
                    &[Keys("shift-left"), Keys("shift-left"), Keys("shift-right")],
                ),
                (end, &[Keys("shift-right"), Keys("shift-right")]),
                (start, &[Keys("ctrl-left"), Keys("ctrl-right")]),
                (end, &[Keys("ctrl-right")]),
                (start, &[Keys("ctrl-backspace")]),
                (end, &[Keys("ctrl-delete")]),
                (start, &[Keys("ctrl-shift-left")]),
                (end, &[Keys("ctrl-shift-right")]),
            ];
            for (at, steps) in scripts {
                pair.same_keys(&mut shell, form, at..at, steps);
            }
        }
    }
    // A word delete across trailing spaces.
    pair.same_keys(&mut shell, "Raven  \n\nLark", 5..5, &[Keys("ctrl-delete")]);
    // R1: a letter typed right after Down at a block's last row lands in the block below, in the
    // same step (no frame between the key and the letter).
    let items = "- Raven\n- Larks";
    pair.reset_note_at(&mut shell, items, 3);
    shell.update(|_, window, cx| {
        let input = pair.note.input(cx);
        move_then_type(&input, "Q", window, cx, |focus, window, cx| {
            focus.dispatch_action(&gpui_component::input::MoveDown, window, cx);
        });
    });
    let typed = pair.note_text(&mut shell);
    assert!(
        typed.starts_with("- Raven\n") && typed.matches('Q').count() == 1,
        "the letter typed right after Down is in the next item: {typed:?}"
    );
    assert_eq!(*pair.note_words.borrow(), typed, "and on_change gave it");
    // Rule V: a list item's mark is a stop at its words' start. Down from a line's start lands
    // there, and the open item leaves its mark drawn.
    let items = "Intro\n- Raven\n- Larks";
    pair.reset_note_at(&mut shell, items, 0);
    shell.press("down");
    let raven = items.find("Raven").unwrap();
    assert_eq!(pair.note_selection(&mut shell), raven..raven);
    let view = shell.inspect(|cx| {
        pair.note
            .model(cx, |model| model.view().map(|view| view.text.to_owned()))
    });
    assert_eq!(
        view.as_deref(),
        Some("Raven"),
        "the open item shows its words only"
    );
    // The same on words with no markup, where the exact byte is the plain editor's: Down into a
    // blank run and a letter, in one update. (A second Down before a frame finds the block
    // beside not laid out for the new seat: it takes that block's nearest end, as ruled.)
    let rooks = "Raven rook\n\nLarks wren";
    let typed = pair.replay(&mut shell, Which::Plain, rooks, 3..3, |shell, which| {
        let input = shell.inspect(|cx| pair.input(which, cx));
        shell.update(move |_, window, cx| {
            move_then_type(&input, "Q", window, cx, |focus, window, cx| {
                focus.dispatch_action(&gpui_component::input::MoveDown, window, cx);
            });
        });
        pair.state(shell, which).0
    });
    assert_eq!(typed[0], "Raven rook\nQ\nLarks wren");
    assert_eq!(
        typed[1], typed[0],
        "the letter after Down lands on the plain editor's byte"
    );
    // R1: Up then Down across a block whose markup is hidden when drawn comes back to the same
    // byte: the run keeps its goal column.
    let marked = "The **strong** words of it\n\nplain words of the line here";
    let start = marked.find("words of the").unwrap() + 2;
    pair.reset_note_at(&mut shell, marked, start);
    shell.press("up up");
    let above = pair.note_selection(&mut shell).start;
    assert!(
        above < marked.find('\n').unwrap(),
        "Up went into the first paragraph: {above}"
    );
    shell.press("down down");
    assert_eq!(
        pair.note_selection(&mut shell),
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
    // A delete to the line's start (a key on macOS only, so sent as its action) takes a list
    // item's mark with its words, as in the plain editor.
    let deleted = pair.replay(&mut shell, Which::Plain, NOTE, at..at, |shell, which| {
        let input = shell.inspect(|cx| pair.input(which, cx));
        shell.update(move |_, window, cx| {
            input.read(cx).focus_handle(cx).dispatch_action(
                &gpui_component::input::DeleteToBeginningOfLine,
                window,
                cx,
            );
        });
        pair.state(shell, which)
    });
    assert!(
        deleted[0].0.contains("\n the ferryman\n"),
        "{:?}",
        deleted[0].0
    );
    assert_eq!(
        deleted[1], deleted[0],
        "the note editor deletes as the plain one"
    );
    // S3: Up and Down are Splat's own. On words with no markup the selection is the plain
    // editor's after every step: Down to the note's end and Up back to its start, and their
    // Shift forms, from several columns (short rows, blank runs, a wrapped paragraph), on all
    // both forms. Then a run that crosses blank runs with Shift and comes back to its anchor.
    let mut steps = vec![Keys("down"); 16];
    steps.extend(vec![Keys("up"); 16]);
    let shifted: Vec<Step> = steps
        .iter()
        .map(|step| match step {
            Keys("down") => Keys("shift-down"),
            _ => Keys("shift-up"),
        })
        .collect();
    for form in forms_of(PLAIN_NOTE) {
        let form = form.as_str();
        pair.reset_note_at(&mut shell, form, 0);
        pair.match_plain_wrap(&mut shell);
        let long = form.find("past the mill").unwrap();
        for at in [0, 3, 12, 19, long] {
            pair.same_keys(&mut shell, form, at..at, &steps);
            pair.same_keys(&mut shell, form, at..at, &shifted);
        }
    }
    // T2: a run holds only from the input after it: End where the caret already is (no move)
    // ends it as in the plain editor, whose column follows the End.
    pair.same_keys(
        &mut shell,
        "Birch grove\nBirch\nBirch grove",
        9..9,
        &[Keys("down"), Keys("end"), Keys("down")],
    );
    let groves = "Birch grove\n\nBirch grove\n\nBirch grove";
    let mut there_and_back = vec![Keys("shift-down"); 4];
    there_and_back.extend(vec![Keys("shift-up"); 4]);
    pair.same_keys(&mut shell, groves, 7..7, &there_and_back);
    pair.reset_note_at(&mut shell, groves, 7);
    shell.press("shift-down shift-down shift-down shift-down");
    assert_eq!(
        pair.note_selection(&mut shell),
        7..groves.rfind("Birch").unwrap() + 7
    );
    shell.press("shift-up shift-up shift-up shift-up");
    assert_eq!(
        pair.note_selection(&mut shell),
        7..7,
        "back at the anchor's column"
    );
    // The run's x is set at its first key: a one-letter row inside the open block does not
    // change it, and the heading below is reached at the first row's column.
    let short = "Maplewood paths\nx\n## Maplewood paths";
    pair.reset_note_at(&mut shell, short, 9);
    shell.press("down");
    assert_eq!(
        pair.note_selection(&mut shell).end,
        short.find("\n##").unwrap()
    );
    shell.press("down");
    let at = pair.note_selection(&mut shell).end;
    let heading = short.find("##").unwrap();
    assert!(
        at >= heading + 6,
        "the x from 'Maplewood' survives the one-letter row: byte {at} in the heading at {heading}"
    );
    // Up and Down across list items from a line start, and their Shift forms. Rule V: an
    // item's mark is a stop at its words' start, so each step lands at the words and the item
    // keeps its mark drawn (the plain editor goes to each line's start).
    let item = NOTE.find("- [x] Feed").unwrap();
    let (pay, feed, oats) = (
        NOTE.find("Pay the").unwrap(),
        NOTE.find("Feed the").unwrap(),
        NOTE.find("Oats").unwrap(),
    );
    let runs = [
        (["up", "down", "down"], [pay..pay, feed..feed, oats..oats]),
        (
            ["shift-up", "shift-down", "shift-down"],
            // V6: the open selection keeps the line's start a stop, so Down comes back to it.
            [pay..item, item..item, item..oats],
        ),
    ];
    for (keys, expected) in runs {
        pair.reset_note_at(&mut shell, NOTE, item);
        for (key, expected) in keys.into_iter().zip(expected) {
            shell.press(key);
            pair.consistent(&mut shell, key);
            assert_eq!(pair.note_selection(&mut shell), expected, "after {key}");
        }
    }
    // Select all, then type; a paste of several blocks; a cut across blocks.
    pair.same_keys(&mut shell, NOTE, at..at, &[Keys("ctrl-a"), Type("z")]);
    pair.same_keys(
        &mut shell,
        NOTE,
        at..at,
        &[Insert("one\n\n- two\n\n> three")],
    );
    let (from, to) = (NOTE.find("Tonight").unwrap(), NOTE.find("Feed").unwrap());
    pair.replay(&mut shell, Which::Plain, NOTE, from..to, |shell, which| {
        shell.press("ctrl-x");
        let (words, selection, _) = pair.state(shell, which);
        assert_eq!(
            words,
            format!("{}{}", &NOTE[..from], &NOTE[to..]),
            "{which:?}: the cut"
        );
        assert_eq!(selection, from..from);
    });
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
    pair.reset_note_at(&mut shell, words, at);
    let caret = |shell: &mut Shell| {
        shell
            .inspect(|cx| pair.note.caret_bounds(cx))
            .expect("the caret is drawn")
    };
    let before = caret(&mut shell);
    shell.press("up");
    let after = caret(&mut shell);
    assert!(
        pair.note_selection(&mut shell).end <= words.find('\n').unwrap(),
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
    pair.reset_note_at(&mut shell, words, at);
    let before = caret(&mut shell);
    shell.press("up");
    let after = caret(&mut shell);
    assert!(pair.note_selection(&mut shell).end < words.find('\n').unwrap());
    assert!(
        (f32::from(after.left()) - f32::from(before.left())).abs() < 20.0,
        "Up kept the caret's x over a stale line: {before:?} then {after:?}"
    );
    // T3: Up from a selection whose start is after a blank line, then a letter before any
    // paint: rule V1, the move starts from the head (not from before the selection, as the text
    // area does), and V2 takes the row directly above: the blank line.
    {
        let words = "Alder road\nAsh path\n\nBirch grove";
        let pair = show(&mut shell, words);
        let start = words.find("Birch").unwrap();
        pair.reset(&mut shell, Which::Note, words, start..start + 2, false);
        let input = shell.inspect(|cx| pair.note.input(cx));
        shell.update(move |_, window, cx| {
            move_then_type(&input, "x", window, cx, |focus, window, cx| {
                focus.dispatch_action(&gpui_component::input::MoveUp, window, cx);
            });
        });
        assert_eq!(
            pair.note_text(&mut shell),
            "Alder road\nAsh path\nx\nBirch grove",
            "Up from a selection's head placed the next typed letter on the row above, before paint"
        );
    }
    // Two caret keys and a letter arrive between paints. All three rows belong to one seat.
    // From the same row, the pixel x from before Home is no longer the caret either.
    let words = "wood\nreed\nfern";
    for at in [words.len(), 3] {
        use gpui_component::input::{MoveDown, MoveToStart};
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, at);
        shell.update(|_, window, cx| {
            let input = pair.note.input(cx);
            move_then_type(&input, "Q", window, cx, |focus, window, cx| {
                focus.dispatch_action(&MoveToStart, window, cx);
                assert_eq!(pair.note.caret(cx), 0);
                focus.dispatch_action(&MoveDown, window, cx);
            });
        });
        assert_eq!(pair.note_text(&mut shell), "wood\nQreed\nfern");
    }
    // T3: no move outlives its event: after Up, a reload, a placed caret and the keyboard elsewhere, the caret stays where it was placed.
    {
        let words = "Alder road\nAsh path\n\nBirch grove";
        let replacement = "Map one\nMap two\nMap three";
        let pair = show(&mut shell, words);
        let start = words.find("Birch").unwrap();
        pair.reset(&mut shell, Which::Note, words, start..start + 2, false);
        let (note, plain) = (pair.note.clone(), pair.plain.clone());
        let now = pair.write(|draft| {
            let TestDraft { words, versions } = draft;
            versions.reset(words, replacement);
        });
        shell.update(move |_, window, cx| {
            let input = note.input(cx);
            input.read(cx).focus_handle(cx).dispatch_action(
                &gpui_component::input::MoveUp,
                window,
                cx,
            );
            note.follow(&now, window, cx);
            note.set_caret(replacement.len(), window, cx);
            plain.focus(window, cx);
        });
        assert_eq!(
            pair.note_selection(&mut shell),
            replacement.len()..replacement.len(),
            "an Up on the old words moved the new load's caret after focus left"
        );
    }
    // T2: the run's x belongs to the selection it left: a press at column 0 then Down lands at column 0.
    {
        let words = "Birch grove\nBirch grove\nBirch grove";
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, 8);
        shell.press("down");
        let start = words.find('\n').unwrap() + 1;
        let at = shell.inspect(|cx| pair.note.bounds_at(start, cx)).unwrap();
        shell.click_at(at.center());
        assert_eq!(pair.note_selection(&mut shell), start..start);
        shell.press("down");
        let last = words.rfind('\n').unwrap() + 1;
        assert_eq!(
            pair.note_selection(&mut shell),
            last..last,
            "Down keeps the clicked column"
        );
    }
    // T5: an exact midpoint between two caret stops goes to the earlier one, as GPUI places a caret.
    {
        let words = "abcdef ABCDEF 0123456789 elm twig";
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, 0);
        shell.inspect(|cx| {
            let entity = pair.note.input(cx);
            let input = entity.read(cx);
            let origin = input.range_to_bounds(&(0..1)).unwrap().left();
            let mut ties = 0;
            for at in 1..words.len() {
                let before = input.range_to_bounds(&(at - 1..at)).unwrap().left();
                let after = input.range_to_bounds(&(at..at + 1)).unwrap().left();
                let middle = before + (after - before) / 2.0;
                let x = middle - origin;
                if after > before && (after - origin) - x == x - (before - origin) {
                    ties += 1;
                    let (hit, _, _) = super::moves::closest_on_row(
                        input,
                        input.display_map(),
                        words,
                        0,
                        middle,
                        None,
                    );
                    assert_eq!(hit, at - 1, "an exact tie goes to the earlier caret stop");
                }
            }
            assert!(ties > 0, "the drawn row contains an exact midpoint");
        });
    }
}

/// An editor's words, selection and whether the caret is at its start (`Pair::state`).
type State = (String, Range<usize>, bool);

/// One step of the random walk (`random_walk`).
#[derive(Clone, Copy, Debug)]
enum Walk {
    Key(&'static str),
    Type(&'static str),
    /// Words on the clipboard, then Ctrl+V.
    Paste(&'static str),
    /// An input method's marked letters (the next step commits them or moves).
    Compose(&'static str),
    Commit(&'static str),
    /// A press at the character this number picks (the open block's or a drawn block's); the
    /// plain editor's caret goes to the same byte.
    Press(u64),
    /// A press on the last caret stop of the drawn row this number picks (the open block's or
    /// a drawn block's): a run of Up and Down from there keeps the x of a row's far end. The
    /// plain editor's caret goes to the byte the press gave.
    PressEnd(u64),
    /// A key's move and a letter with no frame between them.
    Twice(&'static str, &'static str),
    /// Tab away, and the keyboard back.
    TabAway,
    /// A program write of the note's own (new words at the place this number picks) with a
    /// selection there.
    OwnWrite(u64),
    /// New words from elsewhere (a new load) with a selection the number picks.
    Load(u64),
    /// A drag the number picks, then a letter (`walk_drag`). Only the drag seeds have it.
    Drag(u64),
    /// A press, its moves, the wheel or a narrower column, its release and a second press, all before one
    /// frame, the number picks; then a letter (`walk_burst`). Only the drag seeds have it.
    Burst(u64),
    /// The caret at the end of the list, task or quote line this number picks (a program's
    /// caret in both editors), then Enter (`markdown_keys`).
    ListEnter(u64),
    /// Ctrl+B or Ctrl+I on the selection (`markdown_keys`).
    MarkKey(&'static str),
    /// The DM scrolls the note's column to the place this number picks (the plain editor: no
    /// step). Issue 982's walk on a long note.
    Scroll(u64),
    /// The note's column takes the width this number picks, and the plain editor's moves with
    /// it, so both wrap alike. Issue 982's walk of changes.
    Width(u64),
    /// The window's display scale this number picks (both editors). Issue 982's walk of changes.
    Scale(u64),
    /// A captioned figure of an image never drawn before (`f<id>.png`), written a quarter of the
    /// note from the end farther from the caret, so it finishes loading far from the view; the
    /// caret keeps its place. Issue 982's walk of changes.
    Figure(u64),
    /// The note a link names is written, or removed, and the link index loads again (the plain
    /// editor: no step). Issue 982's walk of changes.
    LinkIndex,
    /// A pointer gesture inside the open block, made in both editors at the places of the same
    /// two bytes, the number picks them (`walk_gesture`); then a letter. Only the gesture walk
    /// has it.
    Gesture(Gesture, u64),
}

/// A pointer gesture inside the open block (`Walk::Gesture`): what the library text area does
/// natively in the plain editor, the note editor does by its own rules (rule 1 of the pointer).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    /// A press and its release at byte `a`.
    Click,
    /// Two presses at byte `a`.
    Double,
    /// Three presses at byte `a`.
    Triple,
    /// A press with Shift at byte `a`.
    ShiftClick,
    /// A press at byte `a`, a drag to byte `b`, the release there.
    Drag,
    /// A press at byte `a`, a drag to byte `b`, then left of `b`'s row, the release there.
    DragLeft,
    /// A press at byte `a`, a drag to byte `b`, then right of `b`'s row, the release there.
    DragRight,
    /// A click at byte `a`, a second press there held and dragged to byte `b`.
    DoubleDrag,
    /// Two clicks at byte `a`, a third press there held and dragged to byte `b`.
    TripleDrag,
}

impl Gesture {
    const ALL: [Self; 9] = [
        Self::Click,
        Self::Double,
        Self::Triple,
        Self::ShiftClick,
        Self::Drag,
        Self::DragLeft,
        Self::DragRight,
        Self::DoubleDrag,
        Self::TripleDrag,
    ];
}

impl Walk {
    /// The count this step adds to (`StepCounts`); `after_compose`: the step before it put in
    /// marked letters.
    fn count(self, counts: &mut StepCounts, after_compose: bool) {
        let kind = match self {
            Self::Key(key) if WALK_PAGES.contains(&key) => &mut counts.page,
            Self::Key(_) => &mut counts.key,
            Self::Type(_) => &mut counts.typed,
            Self::Paste(_) => &mut counts.paste,
            Self::Compose(_) => &mut counts.compose,
            Self::Commit(_) => &mut counts.commit,
            Self::Press(_) => &mut counts.press,
            Self::PressEnd(_) => &mut counts.press_end,
            Self::Twice(..) => &mut counts.twice,
            Self::TabAway if after_compose => &mut counts.tab_away_composing,
            Self::TabAway => &mut counts.tab_away,
            Self::OwnWrite(_) => &mut counts.own_write,
            Self::Load(_) => &mut counts.load,
            Self::ListEnter(_) => &mut counts.list_enter,
            Self::MarkKey(_) => &mut counts.mark_key,
            Self::Drag(_) => &mut counts.drag,
            Self::Burst(_) => &mut counts.burst,
            Self::Scroll(_) => &mut counts.scroll,
            Self::Width(_) => &mut counts.width,
            Self::Scale(_) => &mut counts.scale,
            Self::Figure(_) => &mut counts.figure,
            Self::LinkIndex => &mut counts.link_index,
            Self::Gesture(Gesture::Click, _) => &mut counts.click,
            Self::Gesture(Gesture::Double, _) => &mut counts.double,
            Self::Gesture(Gesture::Triple, _) => &mut counts.triple,
            Self::Gesture(Gesture::ShiftClick, _) => &mut counts.shift_click,
            Self::Gesture(Gesture::Drag, _) => &mut counts.source_drag,
            Self::Gesture(Gesture::DragLeft, _) => &mut counts.drag_left,
            Self::Gesture(Gesture::DragRight, _) => &mut counts.drag_right,
            Self::Gesture(Gesture::DoubleDrag, _) => &mut counts.double_drag,
            Self::Gesture(Gesture::TripleDrag, _) => &mut counts.triple_drag,
        };
        *kind += 1;
    }
}

/// Each counted event has one minimum for each kind of walk. Declaring them together keeps
/// a new event in both the sum across seeds and the check for missing coverage.
macro_rules! step_counts {
    ($($kind:ident => $floors:expr),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default)]
        struct StepCounts { $( $kind: usize ),+ }

        impl std::ops::AddAssign for StepCounts {
            fn add_assign(&mut self, other: Self) {
                $( self.$kind += other.$kind; )+
            }
        }

        impl StepCounts {
            fn short(self, walk: WalkOf) -> Vec<String> {
                let counts = [$((stringify!($kind), self.$kind, $floors)),+];
                counts.into_iter()
                    .filter(|(_, ran, floors)| *ran < floors[walk as usize])
                    .map(|(kind, ran, floors)| format!("{kind}: {ran} steps, floor {}", floors[walk as usize]))
                    .collect()
            }
        }
    };
}

// Plain words, markup, long notes, changing layout, drags and gestures (WalkOf order).
step_counts! {
    key => [1800, 1800, LONG_FLOOR[0], CHANGE_FLOOR[0], 0, 0],
    typed => [420, 420, LONG_FLOOR[1], CHANGE_FLOOR[1], 0, 0],
    paste => [55, 55, 0, 0, 0, 0],
    compose => [130, 130, 0, 0, 0, 0],
    commit => [75, 70, 0, 0, 0, 0],
    press => [22, 0, LONG_FLOOR[2], 0, 0, 0],
    press_end => [17, 0, LONG_FLOOR[3], 0, 0, 0],
    twice => [20, 22, 0, 0, 0, 0],
    tab_away => [0, 45, 0, 0, 0, 0],
    tab_away_composing => [25, 27, 0, 0, 0, 0],
    own_write => [27, 28, 0, 0, 0, 0],
    load => [24, 25, 0, 0, 0, 0],
    list_enter => [0, 32, 0, 0, 0, 0],
    mark_key => [0, 40, 0, 0, 0, 0],
    scroll => [0, 0, LONG_FLOOR[4], CHANGE_FLOOR[2], 0, 0],
    page => [0, 0, LONG_FLOOR[5], CHANGE_FLOOR[3], 0, 0],
    width => [0, 0, 0, CHANGE_FLOOR[4], 0, 0],
    scale => [0, 0, 0, CHANGE_FLOOR[5], 0, 0],
    figure => [0, 0, 0, CHANGE_FLOOR[6], 0, 0],
    link_index => [0, 0, 0, CHANGE_FLOOR[7], 0, 0],
    drag => [0, 0, 0, 0, 57, 0],
    burst => [0, 0, 0, 0, BURST_FLOOR, 0],
    click => [0, 0, 0, 0, 0, GESTURE_FLOOR[0]],
    double => [0, 0, 0, 0, 0, GESTURE_FLOOR[1]],
    triple => [0, 0, 0, 0, 0, GESTURE_FLOOR[2]],
    shift_click => [0, 0, 0, 0, 0, GESTURE_FLOOR[3]],
    source_drag => [0, 0, 0, 0, 0, GESTURE_FLOOR[4]],
    drag_left => [0, 0, 0, 0, 0, GESTURE_FLOOR[5]],
    drag_right => [0, 0, 0, 0, 0, GESTURE_FLOOR[6]],
    double_drag => [0, 0, 0, 0, 0, GESTURE_FLOOR[7]],
    triple_drag => [0, 0, 0, 0, 0, GESTURE_FLOOR[8]],
}

/// The page keys of issue 982's walk: they scroll the note's column and move no caret (the plain
/// editor: no step).
const WALK_PAGES: &[&str] = &["pageup", "pagedown"];

thread_local! {
    /// The walk is on a long note (issue 982): a press goes to a place on screen, and after
    /// each step the document's height is its rows' laid out afresh.
    static LONG_WALK: Cell<bool> = const { Cell::new(false) };
    /// The walk of changes' widths (the note's, the plain editor's) and display scale, which
    /// each pass starts from.
    static CHANGE_WALK: Cell<Option<(f32, f32, f32)>> = const { Cell::new(None) };
}

/// Issue 982's walk of changes, on a long note with links: moves, Up and Down, letters,
/// scrolls, page keys, and what changes a row's height without changing its words (a width, the
/// display scale, an image that finishes loading far from the view, a link index that lands).
/// A stream of its own, on seeds of its own: the other walks draw what they drew.
fn change_walk_steps(seed: u64, count: usize) -> Vec<Walk> {
    let mut rng = Seeded(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut steps = Vec::new();
    while steps.len() < count {
        match rng.next() % 100 {
            0..22 => steps.push(Walk::Key(rng.pick(WALK_MOVES))),
            22..40 => steps.push(Walk::Key(rng.pick(WALK_VERTICAL))),
            40..50 => steps.push(Walk::Type(rng.pick(WALK_PLAIN_LETTERS))),
            50..58 => steps.push(Walk::Scroll(rng.next())),
            58..64 => steps.push(Walk::Key(rng.pick(WALK_PAGES))),
            64..73 => steps.push(Walk::Width(rng.next())),
            73..82 => steps.push(Walk::Scale(rng.next())),
            82..92 => steps.push(Walk::Figure(seed * 1000 + steps.len() as u64)),
            _ => steps.push(Walk::LinkIndex),
        }
    }
    steps
}

/// The note columns' widths the walk of changes picks from.
const CHANGE_WIDTHS: [f32; 3] = [430.0, 470.0, 520.0];
/// The display scales the walk of changes picks from.
const CHANGE_SCALES: [f32; 3] = [1.0, 1.25, 1.5];
/// The note the walk of changes' links name: written and removed by its `LinkIndex` steps.
const CHANGE_LINKED: &str = "Fern Ford";

/// A figure step's words (`Walk::Figure`).
fn change_figure(id: u64) -> String {
    format!("*Map {id}* ([image](https://a/f{id}.png))\n\n")
}

/// The campaign's folder: where the walk of changes keeps its art and its linked note.
fn campaign_path(shell: &mut Shell) -> std::path::PathBuf {
    shell.campaign().path
}

/// The note `CHANGE_LINKED` is written when it is not there, else removed; then the notes are
/// read again and the new link index lands.
fn toggle_linked_note(shell: &mut Shell) {
    let path = campaign_path(shell).join(format!("{CHANGE_LINKED}.md"));
    if path.exists() {
        std::fs::remove_file(&path).unwrap();
    } else {
        std::fs::write(&path, format!("# {CHANGE_LINKED}\n\nA shallow ford.\n")).unwrap();
    }
    shell.reload_index(None);
}

/// Issue 982's own stream of walk steps on a long note of plain words: moves, Up and Down,
/// letters, presses, scrolls and the page keys. The other walks' streams are as they were.
fn long_walk_steps(seed: u64, count: usize) -> Vec<Walk> {
    let mut rng = Seeded(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let mut steps = Vec::new();
    while steps.len() < count {
        match rng.next() % 100 {
            0..25 => steps.push(Walk::Key(rng.pick(WALK_MOVES))),
            25..50 => steps.push(Walk::Key(rng.pick(WALK_VERTICAL))),
            50..62 => steps.push(Walk::Type(rng.pick(WALK_PLAIN_LETTERS))),
            62..66 => steps.push(Walk::Key(rng.pick(&["backspace", "enter"]))),
            66..78 => steps.push(Walk::Scroll(rng.next())),
            78..88 => steps.push(Walk::Key(rng.pick(WALK_PAGES))),
            88..94 => steps.push(Walk::Press(rng.next())),
            _ => steps.extend([
                Walk::PressEnd(rng.next()),
                Walk::Key(rng.pick(WALK_VERTICAL)),
            ]),
        }
    }
    steps
}

const WALK_MOVES: &[&str] = &[
    "left",
    "right",
    "shift-left",
    "shift-right",
    "ctrl-left",
    "ctrl-right",
    "ctrl-shift-left",
    "ctrl-shift-right",
    "home",
    "end",
    "ctrl-home",
    "ctrl-end",
];
const WALK_VERTICAL: &[&str] = &["up", "down", "shift-up", "shift-down"];
const WALK_EDITS: &[&str] = &[
    "backspace",
    "delete",
    "ctrl-backspace",
    "ctrl-delete",
    "enter",
    "ctrl-a",
    "ctrl-x",
];
const WALK_LETTERS: &[&str] = &["a", " ", "é", "#", "*", "-", "["];
/// The letters that make no markup: a walk with Up and Down keeps its words free of markup,
/// where a drawn block's row is laid out as its source is.
const WALK_PLAIN_LETTERS: &[&str] = &["a", " ", "é"];

/// Where each line of `words` that starts with a list marker, a task box or a quote mark ends.
fn marked_line_ends(words: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut start = 0;
    for line in words.split('\n') {
        let marks = line.trim_start_matches([' ', '>']);
        let quoted = line.trim_start().starts_with('>');
        let digits = marks.bytes().take_while(u8::is_ascii_digit).count();
        let listed = ["- ", "* ", "+ "]
            .iter()
            .any(|bullet| marks.starts_with(bullet))
            || (digits > 0 && [". ", ") "].iter().any(|d| marks[digits..].starts_with(d)));
        if quoted || listed {
            ends.push(start + line.len());
        }
        start += line.len() + 1;
    }
    ends
}

/// A small seeded generator: the same seed gives the same walk.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[(self.next() % from.len() as u64) as usize]
    }
}

/// `count` steps of a walk from `seed`; with `plain`, only letters that make no markup.
fn walk_steps(seed: u64, count: usize, plain: bool) -> Vec<Walk> {
    let letters = if plain {
        WALK_PLAIN_LETTERS
    } else {
        WALK_LETTERS
    };
    let mut rng = Seeded(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    // The Markdown keys' own stream, and steps of their own between the others: the seed's
    // other steps are the ones it gave before these keys were walked.
    let mut marks = Seeded(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let mut steps = Vec::new();
    // The steps from `rng`: `count` of them (an arm that gives two can make it one more).
    let mut drawn = 0;
    while drawn < count {
        let before = steps.len();
        match rng.next() % 100 {
            0..35 => steps.push(Walk::Key(rng.pick(WALK_MOVES))),
            35..55 => {
                // Rule V checks every Up and Down, whatever came before it.
                steps.push(Walk::Key(rng.pick(WALK_VERTICAL)));
            }
            55..70 => steps.push(Walk::Key(rng.pick(WALK_EDITS))),
            70..88 => steps.push(Walk::Type(rng.pick(letters))),
            88..90 => steps.push(Walk::Paste("Two blocks\n\nof pasted words")),
            90..93 => steps.extend([Walk::Compose("か"), Walk::Commit("か")]),
            93..95 => {
                // A composition, then a move or Tab before any commit. (A press during a
                // composition is K6's, in the open block and in a drawn one.)
                steps.push(Walk::Compose("か"));
                steps.push(match rng.next() % 2 {
                    0 => Walk::TabAway,
                    _ => Walk::Key(rng.pick(WALK_MOVES)),
                });
            }
            // (On markup a press can follow a link or tick a task box: words with no markup.)
            95 if plain => steps.push(Walk::Press(rng.next())),
            // Then Up or Down from a row's far end, where a row that goes on after a soft wrap
            // ends.
            96 if plain => {
                steps.extend([
                    Walk::PressEnd(rng.next()),
                    Walk::Key(rng.pick(WALK_VERTICAL)),
                ]);
            }
            95 | 96 => steps.push(Walk::TabAway),
            97 => {
                let moves: &[&str] = &["right", "left", "down", "up"];
                steps.push(Walk::Twice(rng.pick(moves), rng.pick(letters)));
            }
            98 => steps.push(Walk::OwnWrite(rng.next())),
            _ => steps.push(Walk::Load(rng.next())),
        }
        drawn += steps.len() - before;
        // On markup, the Markdown keys: Ctrl+B and Ctrl+I on the selection there, and Enter at
        // the end of a list, task or quote line. Never between a composition and its end.
        if !plain && marks.next().is_multiple_of(32) {
            steps.push(match marks.next() % 4 {
                0 => Walk::MarkKey("ctrl-b"),
                1 => Walk::MarkKey("ctrl-i"),
                _ => Walk::ListEnter(marks.next()),
            });
        }
    }
    steps
}

enum PressTarget {
    Byte(usize),
    RowEnd(u64),
}

/// Press on the note's measured geometry, then give the plain editor the byte it landed on.
/// Missing geometry fails the step.
fn walk_press(
    pair: &Pair,
    shell: &mut Shell,
    which: Which,
    target: PressTarget,
    landed: &mut Vec<Option<usize>>,
    n: usize,
) -> Result<(), String> {
    if which == Which::Plain {
        if let Some(Some(at)) = landed.get(n).copied() {
            shell.update(|_, _, cx| pair.plain.set_caret(at, cx));
        }
        return Ok(());
    }
    let long = LONG_WALK.get();
    let note = &pair.note;
    let spot = shell.inspect(|cx| {
        let line = Type::Prose.line_px() / 2.0;
        let column = note.scroll(cx).bounds();
        let seen = |spot: &gpui::Point<gpui::Pixels>| !long || column.contains(spot);
        match target {
            // At the byte's own caret place, or the closest drawn stop when it has none in view.
            PressTarget::Byte(at) => note
                .bounds_at(at, cx)
                .map(|bounds| gpui::point(bounds.left(), bounds.center().y))
                .filter(seen)
                .or_else(|| {
                    note.drawn_point(at, cx)
                        .map(|spot| gpui::point(spot.x, spot.y + line))
                        .filter(seen)
                })
                .or_else(|| {
                    note.drawn_stops(cx)
                        .into_iter()
                        .map(|(stop, x, top, _)| (stop, gpui::point(x, top + line)))
                        .filter(|(_, spot)| seen(spot))
                        .min_by_key(|(stop, _)| stop.abs_diff(at))
                        .map(|(_, spot)| spot)
                }),
            // The last caret stop of the drawn row chosen by the seed.
            PressTarget::RowEnd(pick) => {
                let mut rows: Vec<(RowName, gpui::Pixels, gpui::Pixels, gpui::Pixels)> = Vec::new();
                for (_, x, top, name) in note
                    .drawn_stops(cx)
                    .into_iter()
                    .filter(|(_, x, top, _)| seen(&gpui::point(*x, *top + line)))
                {
                    match rows.iter_mut().find(|row| row.0 == name) {
                        Some(row) => (row.1, row.2) = (row.1.min(x), row.2.max(x)),
                        None => rows.push((name, x, x, top)),
                    }
                }
                let (_, first, last, top) =
                    *rows.get((pick % rows.len().max(1) as u64) as usize)?;
                // On the last letter's right half, inside the words (a row of one stop: just past it).
                let x = if last - first > gpui::px(2.0) {
                    last - gpui::px(1.0)
                } else {
                    last + gpui::px(1.0)
                };
                Some(gpui::point(x, top + line))
            }
        }
    });
    landed.resize(n + 1, None);
    let Some(spot) = spot else {
        return Err(match target {
            PressTarget::Byte(at) => format!("a press at byte {at} has no measured place"),
            PressTarget::RowEnd(pick) => {
                format!("a press on row pick {pick} has no measured place")
            }
        });
    };
    shell.click_at(spot);
    landed[n] = Some(pair.note_selection(shell).end);
    Ok(())
}

/// A drag (D1, D3, D7), checked against the layout, not against the editor's own answer for a
/// point (`byte_at`): in the note (whose run comes first), a press on a caret stop that `pick`
/// chooses, moves through more points (stops, left and right of the column, above it, below it
/// over the plain editor), and the release at a target read from the frame on screen just before
/// it. A caret stop is a byte and the place its caret is drawn (`NoteHandle::drawn_stops`: the
/// text area's `range_to_bounds` in the open block, the drawn rows' `rows` elsewhere). The
/// selection's anchor must be the pressed stop's byte, and its head the byte under the release
/// point on the settled frame after the release, read from that frame's stops: a stop's byte;
/// left or right of a row, that row's first or last stop; above the first row, the note's start;
/// below the last, its end. A stop drawn at the same place as another (hidden markup, a soft wrap)
/// may give either. No word may change. Then a letter replaces the selection; the plain editor
/// takes the note's selection and the letter.
fn walk_drag(
    pair: &Pair,
    shell: &mut Shell,
    which: Which,
    pick: u64,
    synced: &Synced,
    n: usize,
) -> Result<(), String> {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    if which == Which::Plain {
        let Some(Some((range, reversed))) = synced.borrow().get(n).cloned() else {
            return Err("the drag's selection was not kept".to_owned());
        };
        shell.update(|_, _, cx| pair.plain.select_with_direction(range, reversed, cx));
        shell.type_text("Q");
        return Ok(());
    }
    let none = gpui::Modifiers::default();
    let note = pair.note.clone();
    let now_words = |shell: &mut Shell| pair.note_text(shell);
    let line = Type::Prose.line_px() / 2.0;
    // The column's view (the target "Note editor" can be the open block's text area).
    let view = |shell: &mut Shell| {
        shell.inspect(|cx| (note.scroll(cx).bounds(), note.scroll(cx).offset()))
    };
    let plain = shell.bounds("Plain editor").ok_or("no plain editor")?;
    // The caret stops of the frame on screen: byte, place, row.
    let stops = |shell: &mut Shell| {
        let (frame, _) = view(shell);
        let stops: Vec<(usize, gpui::Point<gpui::Pixels>, RowName)> = shell
            .inspect(|cx| note.drawn_stops(cx))
            .into_iter()
            .map(|(at, x, top, row)| (at, gpui::point(x, top + line), row))
            .collect();
        (frame, stops)
    };
    // The bytes whose stops are drawn where `stop` is (the same row, the same x).
    let same_place = |stops: &[(usize, gpui::Point<gpui::Pixels>, RowName)],
                      stop: &(usize, gpui::Point<gpui::Pixels>, RowName)| {
        stops
            .iter()
            .filter(|other| {
                other.2 == stop.2
                    && (other.1.x - stop.1.x).abs() < px(0.5)
                    && (other.1.y - stop.1.y).abs() < px(0.5)
            })
            .map(|other| other.0)
            .collect::<Vec<usize>>()
    };
    let in_view = |frame: gpui::Bounds<gpui::Pixels>, at: gpui::Point<gpui::Pixels>| {
        at.y > frame.top() && at.y < frame.bottom() && at.x < frame.right() - px(4.0)
    };
    // An item that opens whole (`- # heading`) has a stop at its line's start, but a press on
    // that mark goes to the item's words. Leave those stops out of the press oracle. An item
    // that opens at its words, even an empty one, has no stop on its mark.
    let marked = |words: &str, at: usize| {
        let line = words[at.min(words.len())..].trim_start_matches(' ');
        (at == 0 || words[..at].ends_with('\n'))
            && (["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark))
                || line.split_once(['.', ')']).is_some_and(|(number, rest)| {
                    !number.is_empty()
                        && number.bytes().all(|b| b.is_ascii_digit())
                        && rest.starts_with(' ')
                }))
    };
    let mut rng = Seeded(pick | 1);
    let (frame, all) = stops(shell);
    let shown: Vec<_> = all
        .iter()
        .filter(|stop| in_view(frame, stop.1) && !marked(&now_words(shell), stop.0))
        .copied()
        .collect();
    if shown.is_empty() {
        return Err(format!(
            "no caret stop in the view {frame:?}: {} stops",
            all.len()
        ));
    }
    let pressed = shown[(rng.next() % shown.len() as u64) as usize];
    let press = gpui::point(pressed.1.x + px(0.5), pressed.1.y);
    // The stop the press reads (on an open block's row, past its last letter's place is its
    // end: `stop_under`), and the bytes drawn at its place.
    let read = |shell: &mut Shell,
                at: gpui::Point<gpui::Pixels>,
                near: &(usize, gpui::Point<gpui::Pixels>, RowName),
                all: &[(usize, gpui::Point<gpui::Pixels>, RowName)]| {
        let byte = stop_under(shell, &note, at);
        let stop = all
            .iter()
            .find(|stop| stop.0 == byte && stop.2 == near.2)
            .copied()
            .unwrap_or(*near);
        same_place(all, &stop)
    };
    let anchors = read(shell, press, &pressed, &all);
    let at_press = all.clone();
    // The seat the hold keeps: a range inside it is the source's own selection.
    let seat_before =
        shell.inspect(|cx| note.model(cx, |model| model.seat().map(|seat| seat.range())));
    shell.mouse(Down, press, none);
    // After the press (it commits marked letters where they are).
    let words = pair.note_text(shell);
    let mut way = Seeded(pick.rotate_left(17) | 1);
    for _ in 0..1 + way.next() % 3 {
        let (frame, all) = stops(shell);
        let shown: Vec<_> = all.iter().filter(|stop| in_view(frame, stop.1)).collect();
        let Some(at) = shown.get((way.next() % shown.len().max(1) as u64) as usize) else {
            break;
        };
        let at = at.1;
        let to = match way.next() % 6 {
            0 => gpui::point(frame.left() - px(30.0), at.y),
            1 => gpui::point(frame.right() + px(30.0), at.y),
            2 => gpui::point(at.x, frame.top() - px(20.0)),
            3 => gpui::point(plain.center().x, plain.top() + px(40.0)),
            _ => at,
        };
        shell.mouse(Move, to, none);
    }
    // Past the slop, so the walk's drag is a drag.
    shell.mouse(Move, gpui::point(press.x, press.y + line * 6.0), none);
    // The target, from the frame on screen now; the release is there.
    let (frame, offset) = view(shell);
    let (_, all) = stops(shell);
    let shown: Vec<_> = all
        .iter()
        .filter(|stop| in_view(frame, stop.1) && !marked(&now_words(shell), stop.0))
        .copied()
        .collect();
    let target = shown
        .get((way.next() % shown.len().max(1) as u64) as usize)
        .cloned()
        .ok_or("no caret stop in view for the target")?;
    let row: Vec<_> = all
        .iter()
        .filter(|stop| stop.2 == target.2 && !marked(&now_words(shell), stop.0))
        .copied()
        .collect();
    let first = row
        .iter()
        .min_by(|a, b| f32::from(a.1.x).total_cmp(&f32::from(b.1.x)));
    let last = row
        .iter()
        .max_by(|a, b| f32::from(a.1.x).total_cmp(&f32::from(b.1.x)));
    let lowest = all.iter().map(|stop| stop.1.y).max().unwrap_or(frame.top());
    let below = gpui::point(plain.center().x, plain.top() + px(40.0));
    let (release, heads): (_, Vec<usize>) = match way.next() % 5 {
        0 if first.is_some() => {
            let first = first.expect("a stop");
            let mut heads = same_place(&all, first);
            heads.push(row.iter().map(|stop| stop.0).min().expect("a stop"));
            (gpui::point(frame.left() - px(30.0), target.1.y), heads)
        }
        // A row's last stop, or the one before it where the row goes on after a soft wrap.
        1 if last.is_some() => {
            let last = last.expect("a stop");
            let mut heads = same_place(&all, last);
            let before = row
                .iter()
                .filter(|stop| stop.1.x < last.1.x - px(0.5))
                .max_by(|a, b| f32::from(a.1.x).total_cmp(&f32::from(b.1.x)));
            heads.extend(before.map(|stop| stop.0));
            // The drawn rows give a soft wrap's byte to the row it starts: right of the row
            // before, the pointer is at that byte.
            heads.extend(
                all.iter()
                    .map(|stop| stop.0)
                    .filter(|&at| at > last.0)
                    .min(),
            );
            (gpui::point(frame.right() + px(30.0), target.1.y), heads)
        }
        2 if offset.y == px(0.0) => (gpui::point(target.1.x, frame.top() - px(20.0)), vec![0]),
        3 if lowest + line < below.y => (below, vec![words.len()]),
        _ => {
            let release = gpui::point(target.1.x + px(0.5), target.1.y);
            (release, read(shell, release, &target, &all))
        }
    };
    shell.mouse(Up, release, none);
    let (now, selection, reversed) = pair.state(shell, Which::Note);
    if now != words {
        return Err(format!("the drag changed the words to {now:?}"));
    }
    // The head is one value: the byte under the release point on the frame before the release
    // (the hold opens no block, so the release reads that frame), from that frame's caret stops;
    // above the first row and below the last, the note's start and end. The selection is the
    // range from the anchor to it, grown to take both marks of a pair or neither
    // (`NoteModel::drawn_range`, the release's own rule, checked on its own in the model).
    // A byte with no stop of its own (hidden markup) next to an expected stop, with no stop
    // between them, is drawn at that stop's place.
    let near = |stops: &[(usize, gpui::Point<gpui::Pixels>, RowName)], wanted: &[usize]| {
        let stop = |at: usize| stops.iter().any(|stop| stop.0 == at);
        let mut near: Vec<usize> = wanted.to_vec();
        for &at in wanted {
            let up = (at + 1..=words.len())
                .filter(|b| words.is_char_boundary(*b))
                .take_while(|b| !stop(*b));
            let down = (0..at)
                .rev()
                .filter(|b| words.is_char_boundary(*b))
                .take_while(|b| !stop(*b));
            near.extend(up.chain(down));
        }
        near.sort_unstable();
        near.dedup();
        near
    };
    let (anchors_near, heads_near) = (near(&at_press, &anchors), near(&all, &heads));
    let mapped: Vec<(Range<usize>, bool)> = shell.inspect(|cx| {
        note.model(cx, |model| {
            anchors_near
                .iter()
                .flat_map(|&anchor| {
                    let seat = seat_before.clone();
                    heads_near.iter().map(move |&head| {
                        let drawn = model.drawn_range(anchor, head, seat.clone());
                        (drawn.range(), drawn.reversed())
                    })
                })
                .collect()
        })
    });
    if !mapped.contains(&(selection.clone(), reversed)) {
        return Err(format!(
            "the drag from {press:?} (stop bytes {anchors:?}) released at {release:?} (aimed at stop bytes {heads:?} on the frame before it) selected {selection:?} (reversed: {reversed}); stops near on that frame: {:?}",
            all.iter()
                .filter(|stop| [selection.start, selection.end]
                    .iter()
                    .any(|b| stop.0.abs_diff(*b) <= 5))
                .collect::<Vec<_>>()
        ));
    }
    {
        let mut synced = synced.borrow_mut();
        synced.resize(n + 1, None);
        synced[n] = Some((selection, reversed));
    }
    shell.type_text("Q");
    Ok(())
}

/// One part of a burst (`walk_burst`).
#[derive(Clone, Copy, Debug)]
enum Burst {
    /// The left button goes down here, as the `n`th press of a quick series.
    Down(gpui::Point<gpui::Pixels>, usize),
    /// The pointer moves here with the left button held.
    Move(gpui::Point<gpui::Pixels>),
    /// The left button comes up here, after the `n`th press of a quick series.
    Up(gpui::Point<gpui::Pixels>, usize),
    /// The wheel here, by this many pixels toward the note's end.
    Wheel(gpui::Point<gpui::Pixels>, f32),
    /// The note's column is this wide from here on (its rows wrap again).
    Width(f32),
}

impl Burst {
    /// The part as the window gets it.
    fn batched(self) -> Vec<crate::gui::harness::Batched> {
        use crate::gui::harness::Batched;
        use gpui::{MouseButton::Left, PlatformInput};
        let modifiers = gpui::Modifiers::default();
        match self {
            Self::Down(position, click_count) => {
                vec![Batched::Input(pointer::down(
                    position,
                    Left,
                    modifiers,
                    click_count,
                ))]
            }
            Self::Move(position) => {
                vec![Batched::Input(pointer::moved(
                    position,
                    Some(Left),
                    modifiers,
                ))]
            }
            Self::Up(position, click_count) => {
                vec![Batched::Input(pointer::up(
                    position,
                    Left,
                    modifiers,
                    click_count,
                ))]
            }
            Self::Wheel(position, down) => {
                vec![Batched::Input(PlatformInput::Scroll(gpui::ScrollEvent {
                    position,
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-down))),
                    modifiers,
                    ..Default::default()
                }))]
            }
            Self::Width(width) => vec![Batched::Then(Box::new(move |window, _| {
                NOTE_WIDTH.with(|kept| kept.set(width));
                window.refresh();
            }))],
        }
    }
}

/// The source ranges of the links in `words` (`[words](target)`, `[[note]]`, `![[note]]`), with
/// the byte before each: a press on one follows it, and a burst's presses are on words.
fn link_ranges(words: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(open) = words[from..].find('[').map(|at| from + at) {
        let rest = &words[open..];
        let end = if rest.starts_with("[[") {
            rest.find("]]").map(|close| open + close + 2)
        } else {
            rest.find("](")
                .and_then(|mid| rest[mid..].find(')').map(|close| open + mid + close + 1))
        };
        match end {
            Some(end) if !words[open..end].contains('\n') => {
                ranges.push(open.saturating_sub(1)..end);
                from = end;
            }
            _ => from = open + 1,
        }
    }
    ranges
}

/// A burst (C): in the note (whose run comes first), a press on a caret stop that `pick`
/// chooses, one to four moves (left or right of the column, onto another stop, below it over
/// the plain editor, back to the press), maybe the wheel or a narrower column among them,
/// the release, and maybe a second press near the first: all before one frame
/// (`Shell::pointer_batch`). The oracle is the same parts one at a time with a settle after each
/// (the drag steps check that path against the layout), from the same words, selection, scroll
/// and width: the words, the selection and its direction must be equal, and after a letter the
/// words too. The walk goes on from the settled run; the plain editor takes its selection and
/// the letter.
fn walk_burst(
    pair: &Pair,
    shell: &mut Shell,
    which: Which,
    pick: u64,
    synced: &Synced,
    n: usize,
) -> Result<(), String> {
    if which == Which::Plain {
        let Some(Some((range, reversed))) = synced.borrow().get(n).cloned() else {
            return Err("the burst's selection was not kept".to_owned());
        };
        shell.update(|_, _, cx| pair.plain.select_with_direction(range, reversed, cx));
        shell.type_text("Q");
        return Ok(());
    }
    // Exercise the same gesture in both views. In Formatted a release across
    // blocks must keep the hidden marks paired. In Source it takes the visible
    // bytes exactly, so that is the selection the plain editor will replay.
    let (words, selection, reversed) = pair.state(shell, Which::Note);
    let offset = shell.inspect(|cx| pair.note.scroll(cx).offset());
    let width = NOTE_WIDTH.get();
    let mut run = |source: bool| {
        // Place the original selection in Source first on every replay.
        // Switching to Formatted then opens the same cell even when the
        // previous drag left the table. Selecting the bytes of a cell
        // directly from elsewhere would open the whole table as Markdown.
        let reset = |shell: &mut Shell| {
            NOTE_WIDTH.with(|kept| kept.set(width));
            if !shell.inspect(|cx| pair.note.is_source(cx)) {
                shell.update(|_, window, cx| pair.note.toggle_source(window, cx));
            }
            pair.reset(shell, Which::Note, &words, selection.clone(), reversed);
            if !source {
                shell.update(|_, window, cx| pair.note.toggle_source(window, cx));
            }
            shell.update(|_, window, cx| {
                pair.note.scroll(cx).set_offset(offset);
                window.refresh();
            });
        };
        reset(shell);
        burst_in_view(pair, shell, pick, reset)
    };
    run(false)?;
    let selected = run(true)?;
    let mut synced = synced.borrow_mut();
    synced.resize(n + 1, None);
    synced[n] = Some(selected);
    Ok(())
}

fn burst_in_view(
    pair: &Pair,
    shell: &mut Shell,
    pick: u64,
    reset: impl Fn(&mut Shell),
) -> Result<(Range<usize>, bool), String> {
    let note = pair.note.clone();
    let line = Type::Prose.line_px() / 2.0;
    let words = pair.note_text(shell);
    let source = shell.inspect(|cx| note.is_source(cx));
    let width = NOTE_WIDTH.get();
    let (frame, offset) = shell.inspect(|cx| (note.scroll(cx).bounds(), note.scroll(cx).offset()));
    let plain = shell.bounds("Plain editor").ok_or("no plain editor")?;
    let drawn = |shell: &mut Shell| shell.inspect(|cx| note.drawn_stops(cx));
    let stops = drawn(shell);
    let links = link_ranges(&words);
    let in_view: Vec<(usize, gpui::Point<gpui::Pixels>)> = stops
        .iter()
        .map(|(at, x, top, _)| (*at, gpui::point(*x, *top + line)))
        .filter(|(_, place)| {
            place.y > frame.top() && place.y < frame.bottom() && place.x < frame.right() - px(4.0)
        })
        .collect();
    // A press is on words (a press on a link follows it); a move may end anywhere: on a link's
    // edge, a table's row, a figure.
    let shown: Vec<gpui::Point<gpui::Pixels>> = in_view
        .iter()
        .filter(|(at, _)| {
            !links
                .iter()
                .any(|link| link.start <= *at && *at <= link.end)
        })
        .map(|(_, place)| *place)
        .collect();
    let anywhere: Vec<gpui::Point<gpui::Pixels>> =
        in_view.iter().map(|(_, place)| *place).collect();
    if shown.is_empty() {
        return Err(format!("no caret stop in the view {frame:?}"));
    }
    let mut rng = Seeded(pick | 1);
    let stop = |rng: &mut Seeded| shown[(rng.next() % shown.len() as u64) as usize];
    let target = |rng: &mut Seeded| anywhere[(rng.next() % anywhere.len() as u64) as usize];
    let press = {
        let at = stop(&mut rng);
        gpui::point(at.x + px(0.5), at.y)
    };
    let mut parts = vec![Burst::Down(press, 1)];
    let mut at = press;
    for _ in 0..1 + rng.next() % 4 {
        at = match rng.next() % 6 {
            0 => gpui::point(frame.left() - px(30.0), stop(&mut rng).y),
            1 => gpui::point(frame.right() + px(30.0), stop(&mut rng).y),
            2 => gpui::point(plain.center().x, plain.top() + px(40.0)),
            3 => press,
            _ => target(&mut rng),
        };
        parts.push(Burst::Move(at));
    }
    // A wheel or a narrower column among the moves (after the press, before the release). No
    // key: a key and the pointer in one frame is not ordinary input (`stale_frames` has keys
    // during a held press and a drag, each on a settled frame).
    let mut extras = Vec::new();
    if rng.next().is_multiple_of(3) {
        let down = if rng.next().is_multiple_of(2) {
            40.0
        } else {
            -40.0
        };
        extras.push(Burst::Wheel(at, down));
    }
    if rng.next().is_multiple_of(4) {
        extras.push(Burst::Width(width - 140.0));
    }
    for extra in extras {
        let place = 1 + (rng.next() % parts.len() as u64) as usize;
        // The wheel turns where the pointer is then.
        let extra = match extra {
            Burst::Wheel(_, down) => {
                let pointer = parts[..place]
                    .iter()
                    .rev()
                    .find_map(|part| match part {
                        Burst::Down(at, _) | Burst::Move(at) => Some(*at),
                        _ => None,
                    })
                    .unwrap_or(press);
                Burst::Wheel(pointer, down)
            }
            extra => extra,
        };
        parts.insert(place, extra);
    }
    parts.push(Burst::Up(at, 1));
    if rng.next().is_multiple_of(3) {
        let again = gpui::point(press.x + px(1.0), press.y);
        parts.extend([Burst::Down(again, 2), Burst::Up(again, 2)]);
    }
    // Both runs from the same frame: the words (as a load: no pointer record is left), the
    // selection, the scroll and the width.
    let restore = |shell: &mut Shell| {
        reset(shell);
        let restored = drawn(shell);
        if restored != stops {
            return Err(format!(
                "the burst's frame could not be made again (source {source}, offset {offset:?}, restored {:?}, stops {} and {}, first difference {:?})",
                shell.inspect(|cx| note.scroll(cx).offset()),
                stops.len(),
                restored.len(),
                stops
                    .iter()
                    .zip(&restored)
                    .find(|(left, right)| left != right)
            ));
        }
        Ok(())
    };
    let mut seen = Vec::new();
    for together in [true, false] {
        restore(shell)?;
        let seat_before =
            { shell.inspect(|cx| note.model(cx, |model| model.seat().map(|seat| seat.range()))) };
        if together {
            let mut batch = Vec::new();
            for part in parts.iter() {
                batch.extend(part.batched());
            }
            shell.pointer_batch(batch);
        } else {
            // While the first press's button is held, no block opens or closes: the seat is the
            // one before the press, and the drawn rows show the selection less the seat, with
            // the paint's own boxes.
            let seat_now = |shell: &mut Shell| {
                shell.inspect(|cx| note.model(cx, |model| model.seat().map(|seat| seat.range())))
            };
            let seat = seat_now(shell);
            let tinted = || crate::gui::kit::markdown::TINTED.with(|tinted| tinted.take());
            for (index, part) in parts.iter().enumerate() {
                tinted();
                shell.pointer_batch(part.batched());
                let held = parts[..=index]
                    .iter()
                    .all(|part| !matches!(part, Burst::Up(..)));
                if !held {
                    continue;
                }
                if seat_now(shell) != seat {
                    return Err(format!(
                        "the seat changed from {seat:?} while the button was held, after {:?}",
                        &parts[..=index]
                    ));
                }
                let painted = tinted();
                let (shown, less, boxes) = shell.read_window(|window, cx| {
                    let (selection, seat, shown) = note.model(cx, |model| {
                        (
                            model.selection().map(|selection| selection.range()),
                            model.seat().map(|seat| seat.range()),
                            model.drawn_selection(),
                        )
                    });
                    let less = selection.map_or(Vec::new(), |selection| {
                        let Some(seat) = seat else {
                            return vec![selection];
                        };
                        [
                            selection.start..selection.end.min(seat.start),
                            selection.start.max(seat.end)..selection.end,
                        ]
                        .into_iter()
                        .filter(|range| range.start < range.end)
                        .collect()
                    });
                    let holding = note.model(cx, |model| model.holding());
                    let boxes: Vec<_> = shown
                        .iter()
                        .flat_map(|range| note.tint(&words, range.clone(), window, cx))
                        .collect();
                    let less = if holding { less } else { Vec::new() };
                    (shown, less, boxes)
                });
                if shown != less || !painted.ends_with(&boxes) {
                    return Err(format!(
                        "while held after {:?}: the Reader shows {shown:?} (painted {} boxes, its rule {}), the selection less the seat is {less:?}",
                        &parts[..=index],
                        painted.len(),
                        boxes.len()
                    ));
                }
            }
        }
        let state = pair.state(shell, Which::Note);
        shell.type_text("Q");
        let typed = pair.note_text(shell);
        // A range that reached past the seat was read on drawn rows: the letter replaced whole
        // constructs or none, so no pair lost one mark. (One inside it is the source's own.)
        let inside = seat_before
            .as_ref()
            .is_some_and(|seat| seat.start <= state.1.start && state.1.end <= seat.end);
        if source {
            let mut expected = words.clone();
            expected.replace_range(state.1.clone(), "Q");
            if typed != expected {
                return Err(format!(
                    "the Source burst {parts:?} replaced more or less than {:?}",
                    state.1
                ));
            }
        } else if let (false, Err(fault)) = (inside, cuts_no_pair(&words, &state.1)) {
            return Err(format!(
                "the burst {parts:?} selected {:?}, which {fault}",
                state.1
            ));
        }
        seen.push((state, typed));
    }
    NOTE_WIDTH.with(|kept| kept.set(width));
    shell.update(|_, window, _| window.refresh());
    let (batched, settled) = (&seen[0], &seen[1]);
    if batched != settled {
        return Err(format!(
            "the burst {parts:?} before one frame gave {batched:?}, one part a frame {settled:?}"
        ));
    }
    let ((now, selection, reversed), _) = settled.clone();
    if now != words {
        return Err(format!("the burst {parts:?} changed the words to {now:?}"));
    }
    Ok((selection, reversed))
}

/// What the note's pass of a gesture step chose and gave (`walk_gesture`): the two bytes, the
/// pointer's offsets from their caret places, and the selection before the letter. The plain
/// editor's pass makes the same gesture at the same bytes and must give the same selection.
#[derive(Clone, Debug)]
struct Gestured {
    bytes: (usize, usize),
    nudge: (f32, f32),
    /// How far the pointer moves while the first press is held, and between the presses.
    tremor: (f32, f32),
    /// The open block's bytes in the note.
    block: Range<usize>,
    selected: (Range<usize>, bool),
    /// The plain editor's pass gave another selection: what differed.
    fault: Option<String>,
    /// Where the note's pass pressed.
    places: String,
}

/// Rule 1 of the pointer: a gesture inside the open block gives what the library text area
/// gives for it. The note's pass (first) picks two bytes `a` and `b` of the open block and an
/// offset of the pointer from each caret place (`pick`); each editor then gets the gesture at
/// its own places of those bytes (its own text area's caret places, read from its own layout:
/// the two text areas are as wide, so they wrap alike), one part a frame. The plain editor's
/// selection and its direction must be the note's; then a letter replaces it in both.
fn walk_gesture(
    pair: &Pair,
    shell: &mut Shell,
    which: Which,
    (gesture, pick): (Gesture, u64),
    kept: &mut Vec<Option<Gestured>>,
    n: usize,
) -> Result<(), String> {
    use gpui::MouseButton::Left;
    let note = pair.note.clone();
    // The open block's bytes in the note, and where its text area's byte 0 is.
    let seat = shell.inspect(|cx| note.model(cx, |model| model.seat().map(|seat| seat.range())));
    let (bytes, nudge, tremor) = match which {
        Which::Note => {
            let seat = seat.clone().ok_or("no block is open")?;
            let words = pair.state(shell, which).0;
            // The block's edges and each row's last character and end: where a word or a line
            // can reach past the block, or a row's end decides.
            let edges = {
                let text = &words[seat.clone()];
                let start = seat.start;
                shell.inspect(|cx| {
                    let input = note.input(cx);
                    let input = input.read(cx);
                    let mut edges = vec![start, start + text.len()];
                    let mut last = None;
                    for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
                        let top = input.range_to_bounds(&(at..at)).map(|caret| caret.top());
                        if top != last && at > 0 {
                            let before =
                                splat_content_ui::note_editor::floor_boundary(text, at - 1);
                            edges.extend([start + before, start + at]);
                        }
                        last = top;
                    }
                    edges
                })
            };
            let mut rng = Seeded(pick | 1);
            let mut byte = || {
                let at = if rng.next().is_multiple_of(3) {
                    rng.pick(&edges)
                } else {
                    seat.start + (rng.next() % (seat.len() as u64 + 1)) as usize
                };
                splat_content_ui::note_editor::floor_boundary(&words, at)
            };
            let bytes = (byte(), byte());
            // Where between the byte's caret place and the next character's: at the place, and
            // inside the glyph at 10 to 90 percent of the way (a ligature's or an emoji's too).
            // The editors have different window origins. Test exact edges and middles
            // in the same coordinate system in `open_block_pointer_matches_the_text_area`.
            let ways = [0.0, 0.1, 0.3, 0.49, 0.7, 0.9];
            let nudge = (rng.pick(&ways), rng.pick(&ways));
            // A hand's tremor: while the first press is held, and between the presses, inside
            // the platform's double-click allowance (gpui_platform_linux `DOUBLE_CLICK_DISTANCE`,
            // 5 px). Each editor gets the same.
            let tremor = (
                rng.pick(&[0.0, 0.0, 0.5, 1.0, 2.0]),
                rng.pick(&[0.0, 0.0, 1.0, 3.0, 4.0, 5.0]),
            );
            (bytes, nudge, tremor)
        }
        Which::Plain => {
            let Some(Some(chosen)) = kept.get(n) else {
                return Err("the note's gesture was not kept".to_owned());
            };
            (chosen.bytes, chosen.nudge, chosen.tremor)
        }
    };
    let start = match which {
        Which::Note => seat.clone().ok_or("no block is open")?.start,
        Which::Plain => 0,
    };
    // Each place from this editor's own text area: a byte's caret place, moved right by the
    // nudge, at its row's middle; left and right of `b`'s row, outside the text area.
    let viewport = shell.size();
    let places = shell.inspect(|cx| {
        let input = pair.input(which, cx);
        let input = input.read(cx);
        let text = input.value().to_string();
        // A byte's caret place, then `way` of the way to the next character's caret place on
        // its row: inside the glyph (a ligature's or an emoji's too). At a row's end, right of
        // the place by `way` of 8 px.
        let place = |at: usize, way: f32| {
            let local = splat_content_ui::note_editor::floor_boundary(&text, at - start);
            let caret = input.range_to_bounds(&(local..local))?;
            let next = text[local..]
                .chars()
                .next()
                .filter(|letter| *letter != '\n')
                .and_then(|letter| {
                    let after = local + letter.len_utf8();
                    input.range_to_bounds(&(after..after))
                })
                .filter(|after| (after.top() - caret.top()).abs() < px(0.5))
                .map_or(caret.left() + px(8.0), |after| after.left());
            let off_edge = if way == 0.0 { px(0.05) } else { px(0.0) };
            Some(gpui::point(
                caret.left() + (next - caret.left()) * way + off_edge,
                caret.center().y,
            ))
        };
        let frame = input.input_bounds();
        let (a, b) = (place(bytes.0, nudge.0)?, place(bytes.1, nudge.1)?);
        // A press outside the window reaches no editor: each point is inside it.
        let inside = |at: gpui::Point<gpui::Pixels>| {
            at.x >= px(0.0) && at.y >= px(0.0) && at.x < viewport.width && at.y < viewport.height
        };
        if !inside(a)
            || !inside(b)
            || !inside(gpui::point(frame.left() - px(24.0), b.y))
            || !inside(gpui::point(frame.right() + px(24.0), b.y))
        {
            return None;
        }
        Some((
            a,
            b,
            gpui::point(frame.left() - px(24.0), b.y),
            gpui::point(frame.right() + px(24.0), b.y),
        ))
    });
    let (a, b, left, right) = places.ok_or_else(|| {
        format!("bytes {bytes:?} have no caret place inside the window in {which:?}")
    })?;
    let down = |at, clicks, shift: bool| {
        pointer::down(
            at,
            Left,
            gpui::Modifiers {
                shift,
                ..Default::default()
            },
            clicks,
        )
    };
    let up = |at, clicks| pointer::up(at, Left, Default::default(), clicks);
    let moved = |at| pointer::moved(at, Some(Left), Default::default());
    // A double or triple press trembles (`tremor`): the first press moves while held, and the
    // later presses come where the pointer went between.
    let (shake, between) = match gesture {
        Gesture::Double | Gesture::Triple | Gesture::DoubleDrag | Gesture::TripleDrag => tremor,
        Gesture::Click
        | Gesture::ShiftClick
        | Gesture::Drag
        | Gesture::DragLeft
        | Gesture::DragRight => (0.0, 0.0),
    };
    let shaken = gpui::point(a.x + px(shake), a.y);
    let again = gpui::point(a.x + px(between), a.y);
    let hover = pointer::hover;
    let clicks = |count: usize| {
        let mut parts = Vec::new();
        for n in 1..=count {
            if n == 1 {
                parts.push(down(a, 1, false));
                if shake != 0.0 {
                    parts.push(moved(shaken));
                }
                parts.push(up(shaken, 1));
                if count > 1 {
                    parts.push(hover(again));
                }
            } else {
                parts.extend([down(again, n, false), up(again, n)]);
            }
        }
        parts
    };
    let held = |count: usize, to: &[gpui::Point<gpui::Pixels>]| {
        let mut parts = clicks(count - 1);
        if count == 1 {
            parts.push(down(a, 1, false));
        } else {
            if count == 2 {
                parts.push(hover(again));
            }
            parts.push(down(again, count, false));
        }
        parts.extend(to.iter().map(|at| moved(*at)));
        parts.push(up(*to.last().expect("a place"), count));
        parts
    };
    let parts = match gesture {
        Gesture::Click => clicks(1),
        Gesture::Double => clicks(2),
        Gesture::Triple => clicks(3),
        Gesture::ShiftClick => vec![down(a, 1, true), up(a, 1)],
        Gesture::Drag => held(1, &[b]),
        Gesture::DragLeft => held(1, &[b, left]),
        Gesture::DragRight => held(1, &[b, right]),
        Gesture::DoubleDrag => held(2, &[b]),
        Gesture::TripleDrag => held(3, &[b]),
    };
    for part in parts {
        shell.pointer_batch(vec![crate::gui::harness::Batched::Input(part)]);
    }
    let (now, selection, reversed) = pair.state(shell, which);
    match which {
        Which::Note => {
            kept.resize(n + 1, None);
            kept[n] = Some(Gestured {
                bytes,
                nudge,
                tremor,
                block: seat.clone().ok_or("no block is open")?,
                selected: (selection, reversed),
                fault: None,
                places: format!("{a:?}, {b:?}, {left:?}, {right:?}"),
            });
        }
        Which::Plain => {
            let kept = kept[n].as_mut().expect("kept above");
            // The plain editor holds the whole note; the open block's text area holds the
            // block's text alone. The library's word and line rules never join across a line
            // break, and a block ends at one, so the plain editor's selection clipped to the
            // block is the text area's in the block's text: at a block's end a double press
            // takes no line break. The plain editor then holds that selection.
            let block = kept.block.clone();
            let clip = |at: usize| at.clamp(block.start, block.end);
            let clipped = clip(selection.start)..clip(selection.end);
            let (selection, reversed) = if clipped == selection {
                (selection, reversed)
            } else {
                let reversed = reversed && !clipped.is_empty();
                let (plain, range) = (pair.plain.clone(), clipped.clone());
                shell.update(move |_, _, cx| plain.select_with_direction(range, reversed, cx));
                (clipped, reversed)
            };
            if kept.selected != (selection.clone(), reversed) {
                // The words around the two bytes, as the plain editor holds them now.
                let around = |at: usize| {
                    let at = splat_content_ui::note_editor::floor_boundary(&now, at);
                    let from =
                        splat_content_ui::note_editor::floor_boundary(&now, at.saturating_sub(8));
                    let to = splat_content_ui::note_editor::floor_boundary(
                        &now,
                        (at + 8).min(now.len()),
                    );
                    format!("{:?}|{:?}", &now[from..at], &now[at..to])
                };
                kept.fault = Some(format!(
                    "{gesture:?} from byte {} ({}) to byte {} ({}) (nudged {nudge:?}, tremor {tremor:?}): the note editor selected {:?} (pressed at {}), the library text area {:?} (at {a:?}, {b:?}, {left:?}, {right:?})",
                    bytes.0,
                    around(bytes.0),
                    bytes.1,
                    around(bytes.1),
                    kept.selected,
                    kept.places,
                    (selection, reversed),
                ));
            }
        }
    }
    shell.type_text("Q");
    Ok(())
}

/// A word longer than the word rule looks (128 characters on each side).
const LONG_WORD: &str = "ferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferrymanferryman";

/// The gesture walk's notes: paragraphs of plain words, with numbers with dots, marks next to
/// words, lines that wrap, and blanks at line ends (a paragraph's line that ends in spaces).
fn gesture_note(seed: u64) -> String {
    // Ligatures (`ffi`, `fi`, `fl`), letters with accents of their own (`ï`, `é`), an emoji of
    // one glyph, a tab; and now and then `LONG_WORD`, past the word rule's 128 characters. A
    // joined emoji, combining accents and right-to-left words are covered pixel by pixel in
    // `open_block_pointer_matches_the_text_area`.
    const WORDS: &[&str] = &[
        "ford",
        "ferryman",
        "toll",
        "12.50",
        "3.5",
        "v2.0",
        "(east)",
        "road,",
        "gate.",
        "river;",
        "naïve",
        "élan",
        "north-west",
        "a/b",
        "\"dawn\"",
        "why?",
        "now!",
        "x_y",
        "1,200",
        "rope:",
        "lantern",
        "moss",
        "and",
        "the",
        "at",
        "by",
        "official",
        "fish",
        "waffle",
        "🚀",
        "a\tb",
    ];
    let mut rng = Seeded(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut note = String::new();
    for paragraph in 0..3 {
        if paragraph > 0 {
            note.push_str("\n\n");
        }
        let lines = 1 + rng.next() % 2;
        for line in 0..lines {
            if line > 0 {
                note.push('\n');
            }
            let count = 3 + rng.next() % 14;
            let mut words: Vec<&str> = (0..count).map(|_| rng.pick(WORDS)).collect();
            if rng.next().is_multiple_of(5) {
                words.push(LONG_WORD);
            }
            note.push_str(&words.join(" "));
            // Blanks at the line's end.
            if rng.next().is_multiple_of(3) {
                note.push_str(rng.pick(&[" ", "  ", "   "]));
            }
        }
    }
    note
}

/// The gesture walk's steps: mostly gestures, between them moves, letters and presses that
/// open another block.
fn gesture_walk_steps(seed: u64, count: usize) -> Vec<Walk> {
    let mut rng = Seeded(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
    let mut steps = Vec::new();
    while steps.len() < count {
        match rng.next() % 100 {
            0..12 => steps.push(Walk::Key(rng.pick(WALK_MOVES))),
            12..20 => steps.push(Walk::Type(rng.pick(WALK_PLAIN_LETTERS))),
            20..28 => steps.push(Walk::Press(rng.next())),
            _ => steps.push(Walk::Gesture(rng.pick(&Gesture::ALL), rng.next())),
        }
    }
    steps
}

/// The gesture walk's seeds and length, and the floor of each gesture: about four fifths of
/// what the seeds give.
const GESTURE_SEEDS: std::ops::Range<u64> = 1..9;
const GESTURE_LENGTH: usize = 40;
const GESTURE_FLOOR: [usize; 9] = [28, 15, 18, 20, 19, 20, 17, 18, 21];

/// Rule 1 of the pointer on every seed of the gesture walk, each on a note of its own
/// (`gesture_note`): every step agrees with the plain editor, and each gesture ran its floor.
fn gesture_seeds(pair: &Pair, shell: &mut Shell) {
    // The walk compares two layouts: they must wrap alike, or the walk fails here. Lines that
    // end near the width, and each paragraph of each seed's note.
    let mut lines: Vec<String> = (4..18)
        .flat_map(|n| {
            ["", "i", "il", "ill", ".", "..", " the", " for"]
                .map(|extra| format!("{}{extra} gate", "ferry ".repeat(n)))
        })
        .collect();
    for seed in GESTURE_SEEDS {
        lines.extend(gesture_note(seed).split("\n\n").map(str::to_owned));
    }
    let unlike: Vec<String> = lines
        .iter()
        .filter_map(|words| {
            let [note, plain] = pair.replay(shell, Which::Note, words, 0..0, |shell, which| {
                shell.inspect(|cx| row_starts(pair.input(which, cx).read(cx), words))
            });
            (note != plain).then(|| format!("{words:?}: note rows {note:?}, plain rows {plain:?}"))
        })
        .collect();
    assert!(
        unlike.is_empty(),
        "the two editors wrap alike:\n{}",
        unlike.join("\n")
    );
    let mut counts = WalkCounts::default();
    let mut failed = Vec::new();
    for seed in GESTURE_SEEDS {
        let words = gesture_note(seed);
        let steps = gesture_walk_steps(seed, GESTURE_LENGTH);
        match random_walk(pair, shell, &words, seed, &steps) {
            Ok(walked) => counts += walked,
            Err(fault) => failed.push(fault),
        }
    }
    eprintln!("gesture walk compared: {counts:?}");
    assert!(
        failed.is_empty(),
        "a gesture inside the open block gives what the library text area gives:\n{}",
        failed.join("\n")
    );
    let short = counts.kinds.short(WalkOf::Gesture);
    assert!(short.is_empty(), "each gesture ran its floor: {short:#?}");
}

/// The walk's steps with drags in a stream of their own (`Walk::Drag`): the steps of
/// `walk_steps` are the same as for its seeds without drags, and a drag goes before about one in
/// six of them. Not right after marked letters: the press commits them, and the bytes the drag
/// is checked against are read before it (a press during a composition is K6's).
fn walk_drag_steps(seed: u64, count: usize, plain: bool) -> Vec<Walk> {
    let mut drags = Seeded(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    // The bursts' own stream: the other steps, drags among them, are the ones the seed gave
    // before bursts were walked.
    let mut bursts = Seeded(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
    let mut steps: Vec<Walk> = Vec::new();
    for step in walk_steps(seed, count, plain) {
        let marked = matches!(steps.last(), Some(Walk::Compose(_)));
        if drags.next().is_multiple_of(6) && !marked {
            steps.push(Walk::Drag(drags.next()));
        }
        if bursts.next().is_multiple_of(6) && !marked {
            steps.push(Walk::Burst(bursts.next()));
        }
        steps.push(step);
    }
    steps
}

/// The drag seeds' walks, then one failure naming each seed that disagreed; the drags ran at
/// least their floor (`StepCounts::short`).
fn walk_drag_seeds(shell: &mut Shell, forms: &[String; 2], seeds: std::ops::Range<u64>) {
    let mut counts = WalkCounts::default();
    let mut failed = Vec::new();
    for seed in seeds.clone() {
        let words = &forms[(seed % 2) as usize];
        let steps = walk_drag_steps(seed, WALK_DRAG_LENGTH, false);
        // Each seed on a pair of its own: no scroll or record of a seed before it.
        let pair = show_source(shell, words);
        match random_walk(&pair, shell, words, seed, &steps) {
            Ok(walked) => counts += walked,
            Err(fault) => failed.push(fault),
        }
    }
    eprintln!(
        "drag walk of {} seeds compared: {counts:?}",
        seeds.end - seeds.start
    );
    assert!(
        failed.is_empty(),
        "the note editor and the plain editor agree on every drag seed:\n{}",
        failed.join("\n")
    );
    let short = counts.kinds.short(WalkOf::Drag);
    assert!(
        short.is_empty(),
        "the drag seeds ran their floor of drags: {short:#?}"
    );
}

/// A row's name: its block's source start and its line in the block.
type RowName = (usize, usize);

/// What the drawn document showed around a vertical step, in the document's own coordinates
/// (the column's scroll taken out): its caret stops with their rows' names, the caret as the
/// text area drew it (when it drew one inside its rows) and the open block's line height.
struct Drawn {
    stops: Vec<(usize, gpui::Pixels, gpui::Pixels, RowName)>,
    caret: Option<(gpui::Pixels, gpui::Pixels)>,
    /// The open block's bytes (its rows are the text area's).
    seat: Option<Range<usize>>,
}

fn drawn_now(pair: &Pair, shell: &mut Shell) -> Option<Drawn> {
    shell.inspect(|cx| {
        let scroll = pair.note.scroll(cx).offset().y;
        let input = pair.note.input(cx);
        let input = input.read(cx);
        let line = input.line_height()?;
        let area = input.input_bounds();
        let caret = pair.note.drawn_caret(cx).filter(|caret| {
            caret.top() >= area.top() - gpui::px(1.0)
                && caret.bottom() <= area.bottom() + gpui::px(1.0)
        });
        let seat = pair
            .note
            .model(cx, |model| model.seat().map(|seat| seat.range()));
        Some(Drawn {
            seat,
            stops: pair
                .note
                .stops_for(crate::gui::kit::markdown::RowStops::Navigation, cx)
                .into_iter()
                .map(|(at, x, top, name)| (at, x, top - scroll, name))
                .collect(),
            caret: caret.map(|caret| {
                (
                    caret.left(),
                    caret.top() - (line - caret.size.height) / 2.0 - scroll,
                )
            }),
        })
    })
}

/// The stop where byte `at` is drawn: with two (a soft wrap), the one the caret is drawn at when
/// `at` is the caret (`caret`), else the next row's start, where a caret at the wrap is placed.
fn stop_of(drawn: &Drawn, at: usize, caret: bool) -> Option<(gpui::Pixels, gpui::Pixels, RowName)> {
    let mut stops = drawn
        .stops
        .iter()
        .filter(|stop| stop.0 == at)
        .map(|stop| (stop.1, stop.2, stop.3));
    let first = stops.next()?;
    let Some((x, top)) = drawn.caret.filter(|_| caret) else {
        return Some(
            std::iter::once(first)
                .chain(stops)
                .max_by(|a, b| f32::from(a.1).total_cmp(&f32::from(b.1)))
                .unwrap_or(first),
        );
    };
    let far = |stop: &(gpui::Pixels, gpui::Pixels, RowName)| {
        (f32::from(stop.0) - f32::from(x)).abs() + (f32::from(stop.1) - f32::from(top)).abs()
    };
    Some(
        std::iter::once(first)
            .chain(stops)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap_or(first),
    )
}

/// A run of Up and Down keys in the walk: its goal x, Shift or not, and the last step's key,
/// head before and after, and whether it was clamped (a short row, a blank row, the edge).
struct VerticalRun {
    goal: gpui::Pixels,
    shift: bool,
    /// The last step's key, start byte, head, whether it was clamped, and its start row.
    last: Option<(&'static str, usize, usize, bool, RowName)>,
}

/// One vertical step of the note, for rule V: the key, the drawn document before and after,
/// the head before and after, and the selection and words before.
struct VerticalStep<'a> {
    key: &'static str,
    before: &'a Drawn,
    /// The drawn document after the step; `None` when a letter followed with no frame between
    /// (V4 and V5 then have nothing to read: V2, V3 and V6 are checked on `before`).
    after: Option<&'a Drawn>,
    head_before: usize,
    head: usize,
    selection_before: Range<usize>,
    words: &'a str,
}

/// Rule V after a vertical step of the note (`docs/design-system.md`, Note editor): the move
/// starts at the caret as drawn, ends on the drawn row directly above or below (at the note's
/// edge the caret stays), takes the stop on that row nearest the run's x, is drawn on that row, and is
/// where the next letter goes; Down then Up with no clamp comes back to the same byte. Rows are
/// named (block, line), so a row whose y moves when a block opens is still the same row. An
/// error names the rule.
fn check_v(step: &VerticalStep<'_>, run: &mut Option<VerticalRun>) -> Result<(), String> {
    let VerticalStep {
        key,
        before,
        after,
        head,
        ..
    } = *step;
    let shift = key.starts_with("shift");
    let up = key.ends_with("up");
    let near = |a: gpui::Pixels, b: gpui::Pixels, by: f32| (f32::from(a) - f32::from(b)).abs() < by;
    let px = gpui::px;
    // V1: the move starts at the head where it is drawn, with a selection too (a plain move
    // from a selection starts a run, and leaves a caret).
    let range = step.selection_before.clone();
    let collapse = !shift && !range.is_empty();
    let from = step.head_before;
    let missing = || format!("missing geometry for {key} from byte {from} to {head}");
    // With a selection no caret is drawn at the head: a head on a soft wrap starts on the next
    // row, as the editor places it.
    let Some((start_x, _, from_row)) = stop_of(before, from, !collapse) else {
        return Err(missing());
    };
    let after = match after {
        Some(after) => Some((after, stop_of(after, head, true).ok_or_else(missing)?)),
        None => None,
    };
    // One run of Up and Down keys, Shift or not, keeps one x; a plain move from a selection
    // starts a run.
    let goes_on = run.is_some() && !collapse;
    if !goes_on {
        *run = Some(VerticalRun {
            goal: start_x,
            shift,
            last: None,
        });
    }
    let current = run.as_mut().expect("a run");
    let goal = current.goal;
    // The drawn document's rows, in order, by name.
    let mut rows: Vec<(f32, RowName)> = Vec::new();
    for stop in &before.stops {
        if !rows.iter().any(|row| row.1 == stop.3) {
            rows.push((f32::from(stop.2), stop.3));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(at) = rows.iter().position(|row| row.1 == from_row) else {
        return Err(format!(
            "missing geometry for {key} from byte {from} to {head}"
        ));
    };
    let expected = if up {
        at.checked_sub(1)
    } else {
        Some(at + 1).filter(|at| *at < rows.len())
    };
    let edge = expected.is_none();
    let expected = expected.map_or(from_row, |at| rows[at].1);
    if edge && shift {
        // Shift past the note's edge: the note's start or end.
        let end = if up { 0 } else { step.words.len() };
        if head != end {
            return Err(format!(
                "V2: {key} from byte {from} on the note's edge row went to byte {head}, not {end}"
            ));
        }
        current.last = Some((key, from, head, true, from_row));
        return Ok(());
    }
    if edge {
        // V2: a plain key on the note's first or last row leaves the caret at the head (a
        // selection becomes a caret there); the run keeps its x.
        if head != from {
            return Err(format!(
                "V2: {key} from byte {from} on the note's edge row went to byte {head}; the caret stays"
            ));
        }
        current.last = Some((key, from, head, true, from_row));
        return Ok(());
    }
    // V2: the byte taken is on the row directly above or below in the drawn document.
    let on_row: Vec<_> = before
        .stops
        .iter()
        .filter(|stop| stop.3 == expected)
        .collect();
    if !on_row.iter().any(|stop| stop.0 == head) {
        return Err(format!(
            "V2: {key} went from byte {from} on row {from_row:?} to byte {head}, not on row {expected:?} beside it"
        ));
    }
    // V4: the caret is then drawn on that row. A row that keeps its name (the open block's,
    // or a drawn row that did not open) is found by name. A drawn row that opens can lay out
    // again (its drawn words are not its source: marks), so its name can change: the caret's
    // row then holds the named row's bytes around the caret (the head and the stop before and
    // after it, where they exist), and lies on the caret's source line.
    let bytes_of = |drawn: &Drawn, name: RowName| -> Vec<usize> {
        let mut bytes: Vec<usize> = drawn
            .stops
            .iter()
            .filter(|stop| stop.3 == name)
            .map(|stop| stop.0)
            .collect();
        bytes.sort_unstable();
        bytes.dedup();
        bytes
    };
    let named = bytes_of(before, expected);
    // A row of the open block keeps its name: by name only.
    let was_open = before
        .seat
        .as_ref()
        .is_some_and(|seat| named.iter().all(|at| seat.start <= *at && *at <= seat.end));
    let same_row = |after: &Drawn, row_after: RowName| {
        row_after == expected
            || !was_open && {
                let now = bytes_of(after, row_after);
                let index = named.iter().position(|at| *at == head);
                let around = index.map(|index| {
                    [index.checked_sub(1), Some(index), Some(index + 1)]
                        .into_iter()
                        .flatten()
                        .filter_map(|at| named.get(at).copied())
                        .collect::<Vec<_>>()
                });
                let words = step.words;
                let line = |at: usize| {
                    let start = words[..at].rfind('\n').map_or(0, |newline| newline + 1);
                    let end = words[at..]
                        .find('\n')
                        .map_or(words.len(), |newline| at + newline);
                    start..=end
                };
                let on_line = |at: &usize| line(head).contains(at);
                around.is_some_and(|around| around.iter().all(|at| now.contains(at)))
                    && now.iter().all(on_line)
            }
    };
    if let Some((after, (_, _, row_after))) = after
        && !same_row(after, row_after)
    {
        return Err(format!(
            "V4: after {key} the caret at byte {head} is drawn on row {row_after:?} ({:?}), not on row {expected:?} ({named:?})",
            bytes_of(after, row_after)
        ));
    }
    // V3: the stop nearest the run's x, of the stops the caret can be drawn at on that row
    // (not the end of a row that goes on after a soft wrap, where the caret is drawn on the
    // next row).
    let words = step.words;
    let last = on_row
        .iter()
        .map(|stop| stop.1)
        .fold(px(f32::MIN), |a, b| if b > a { b } else { a });
    let reachable: Vec<_> = on_row
        .iter()
        .filter(|stop| {
            let next = words[stop.0..]
                .chars()
                .next()
                .filter(|letter| *letter != '\n')
                .map(|letter| stop.0 + letter.len_utf8());
            // A soft wrap's byte is a stop of both rows (the caret at it is drawn on the next
            // row); a block's own next row (a figure's caption) shares none.
            let shared = before
                .stops
                .iter()
                .any(|other| other.0 == stop.0 && other.3 != stop.3);
            let wraps = near(stop.1, last, 0.01)
                && shared
                && next.is_some_and(|next| {
                    before
                        .stops
                        .iter()
                        .any(|other| other.0 == next && other.3 != stop.3)
                        && !before
                            .stops
                            .iter()
                            .any(|other| other.0 == next && other.3 == stop.3)
                });
            !wraps
        })
        .collect();
    let distance_of = |x: gpui::Pixels| (f32::from(x) - f32::from(goal)).abs();
    let head_x = reachable
        .iter()
        .filter(|stop| stop.0 == head)
        .map(|stop| stop.1)
        .min_by(|a, b| distance_of(*a).total_cmp(&distance_of(*b)));
    let best = reachable
        .iter()
        .map(|stop| distance_of(stop.1))
        .fold(f32::MAX, f32::min);
    let clamped = reachable.iter().all(|stop| stop.1 < goal - px(0.5))
        || reachable.iter().all(|stop| stop.1 > goal + px(0.5))
        || reachable.len() < 2;
    // V6: Down then Up (or Up then Down) with no clamp between returns to the same byte when the
    // run started on a stop of its drawn row (as that row is drawn when the run comes back: a
    // block that opened or closed between draws its row anew); otherwise it returns to the stop
    // of that row nearest the run's x, read here from the row's stops. A step that comes back
    // so is the one step V3's nearest stop does not bind: a row drawn anew can put another stop
    // nearer the run's x.
    let mut comes_back = false;
    if let Some((last, last_from, _, last_clamped, last_row)) = current.last
        && last.ends_with("up") != up
        && !last_clamped
        && !clamped
    {
        if expected != last_row {
            return Err(format!(
                "V6: {last} then {key} went to row {expected:?}, not back to row {last_row:?}"
            ));
        }
        let returnable = reachable.iter().any(|stop| stop.0 == last_from);
        let nearest = reachable
            .iter()
            .min_by(|a, b| distance_of(a.1).total_cmp(&distance_of(b.1)))
            .map(|stop| stop.0);
        let back = if returnable { Some(last_from) } else { nearest };
        comes_back = returnable && head == last_from;
        let tie = reachable.iter().any(|stop| {
            stop.0 == head
                && Some(stop.0) != back
                && !returnable
                && (distance_of(stop.1) - best).abs() <= 0.5
        });
        if back != Some(head) && !tie {
            return Err(format!(
                "V6: {last} then {key} went from byte {last_from} to {head}, not back to {back:?} (a stop of the row: {returnable})"
            ));
        }
    }
    // The independent reading: the row's reachable stop nearest the run's x. A row with no
    // reachable stop, or a head that is not one, fails.
    let Some(head_x) = head_x else {
        let mut row_stops: Vec<_> = reachable.iter().map(|stop| stop.0).collect();
        row_stops.sort_unstable();
        let all: Vec<_> = before
            .stops
            .iter()
            .filter(|stop| stop.0 >= head.saturating_sub(2) && stop.0 <= head + 4)
            .map(|stop| (stop.0, f32::from(stop.1), f32::from(stop.2), stop.3))
            .collect();
        return Err(format!(
            "V3: {key} took byte {head}, which is no reachable stop of row {expected:?}: {row_stops:?}; stops near it {all:?}"
        ));
    };
    if !comes_back && distance_of(head_x) > best + 0.5 {
        let mut row_stops: Vec<_> = reachable
            .iter()
            .map(|stop| (stop.0, f32::from(stop.1)))
            .collect();
        row_stops.sort_by(|a, b| a.1.total_cmp(&b.1));
        return Err(format!(
            "V3: {key} took byte {head} at x {head_x:?}, not the stop nearest the run's x {goal:?} on its row: {row_stops:?}"
        ));
    }
    // V5: the caret is drawn at the byte the next letter goes to.
    if let Some((after, (head_x_after, top_after, _))) = after
        && let Some((x, top)) = after.caret
        && !(near(x, head_x_after, 0.5) && near(top, top_after, 1.5))
    {
        return Err(format!(
            "V5: after {key} the caret is drawn at x {x:?}, byte {head} at {head_x_after:?}"
        ));
    }
    current.last = Some((key, from, head, clamped, from_row));
    Ok(())
}

/// How many steps of a walk were compared with what: the plain editor (`plain`, composition
/// steps among them after their marked letters, `composed`), rule V (`rule_v`), a letter typed
/// after a vertical move (`typed_after`, V5), and a move and a letter in one frame (`twice`).
#[derive(Clone, Copy, Debug, Default)]
struct WalkCounts {
    plain: usize,
    composed: usize,
    rule_v: usize,
    typed_after: usize,
    twice: usize,
    /// Steps after which the document's height was checked against its rows laid out afresh
    /// (the long walks).
    heights: usize,
    /// Each kind of step whose result was compared with the plain editor's.
    kinds: StepCounts,
}

impl std::ops::AddAssign for WalkCounts {
    fn add_assign(&mut self, other: Self) {
        self.plain += other.plain;
        self.composed += other.composed;
        self.rule_v += other.rule_v;
        self.typed_after += other.typed_after;
        self.twice += other.twice;
        self.heights += other.heights;
        self.kinds += other.kinds;
    }
}

/// The words and selection as they would be with the marked letters committed where they are:
/// the note's model words with the open block's text area words in the seat, or the plain
/// editor's text area.
fn composed_state(pair: &Pair, shell: &mut Shell, which: Which) -> (String, Range<usize>, bool) {
    shell.inspect(|cx| {
        let input = pair.input(which, cx);
        let input = input.read(cx);
        let (value, range, reversed) = (
            input.value().to_string(),
            input.selected_range(),
            input.is_selection_reversed(),
        );
        match which {
            Which::Plain => (value, range, reversed),
            Which::Note => pair.note.model(cx, |model| {
                let seat = model.seat().map_or(0..0, |seat| seat.range());
                let source = model.source();
                let words = format!("{}{value}{}", &source[..seat.start], &source[seat.end..]);
                let shift = |at: usize| at + seat.start;
                (words, shift(range.start)..shift(range.end), reversed)
            }),
        }
    })
}

/// Per step of the walk, the selection (and its direction) a vertical move of the note left: the
/// plain editor takes it at that step.
type Synced = Rc<RefCell<Vec<Option<(Range<usize>, bool)>>>>;

/// S8: one seeded random walk run on the note editor and on the plain source editor from the
/// same words and caret, compared after every step: words and selection agree. After every step
/// of the note's also: the words `on_change` gave are the model's, the selection is on character
/// boundaries, and the text area holds the seat's text (`consistent`). A failure names the seed
/// and the steps.
fn random_walk(
    pair: &Pair,
    shell: &mut Shell,
    words: &str,
    seed: u64,
    steps: &[Walk],
) -> Result<WalkCounts, String> {
    let mut counts = WalkCounts::default();
    // Per step, a letter typed after the vertical move (V5): the note's pass picks one vertical
    // step in four, and the plain editor types it too.
    let mut typed_after = vec![false; steps.len()];
    let mut verticals = 0usize;
    let start = {
        let mut rng = Seeded(seed | 1);
        let at = (rng.next() % (words.len() as u64 + 1)) as usize;
        splat_content_ui::note_editor::floor_boundary(words, at)
    };
    // Per editor, the state after each step (`None` while letters are marked).
    let mut seen: Vec<Vec<Option<State>>> = Vec::new();
    // The note first: a press's landing byte is the plain editor's caret for that step, and a
    // vertical move's selection is the plain editor's for that step (Up and Down are checked
    // by rule V, not against the plain editor).
    let mut landed = Vec::new();
    // Where each figure step wrote its figure, in the note's pass, for the plain editor's.
    let mut figure_at: Vec<Option<usize>> = Vec::new();
    let synced: Synced = Rc::default();
    // What the note's pass of each gesture step chose and gave, for the plain editor's.
    let mut gestured: Vec<Option<Gestured>> = Vec::new();
    let mut run: Option<VerticalRun> = None;
    for which in [Which::Note, Which::Plain] {
        // The walk of changes: each pass starts at the same widths and display scale.
        if let Some((note_width, plain_width, scale)) = CHANGE_WALK.get() {
            NOTE_WIDTH.with(|width| width.set(note_width));
            PLAIN_WIDTH.with(|width| width.set(plain_width));
            shell.update(move |_, window, _| window.set_scale_factor(scale));
        }
        // A tab or a drag outside the note can reach the plain editor. Keep
        // its real tab stop and bounds for the whole pass in those walks.
        let needs_both = which == Which::Note
            && steps
                .iter()
                .any(|s| matches!(s, Walk::TabAway | Walk::Drag(_) | Walk::Burst(_)));
        pair.only.set((!needs_both).then_some(which));
        pair.reset(shell, which, words, start..start, false);
        let mut states = Vec::new();
        let mut composing = false;
        for (n, step) in steps.iter().enumerate() {
            let (note, plain) = (pair.note.clone(), pair.plain.clone());
            // A move during a composition: the platform's input method commits the marked
            // letters where they are. The note does that itself; the plain editor is told.
            if composing && which == Which::Plain && !matches!(step, Walk::Commit(_)) {
                let input = plain.input();
                shell.update(move |_, window, cx| {
                    input.update(cx, |input, cx| input.unmark_text(window, cx));
                });
            }
            composing = matches!(step, Walk::Compose(_));
            let vertical_key = matches!(step, Walk::Key(key) if WALK_VERTICAL.contains(key));
            // A move and a letter with no frame between: the move goes on the run of Up and Down
            // before it, and the letter ends it.
            let twice_vertical =
                matches!(step, Walk::Twice(key, _) if *key == "down" || *key == "up");
            // A width, a display scale, a link index that lands or a scroll is no input of the
            // note: a run of Up and Down goes on across it, as the note keeps its run's x
            // (issue 1001: Shift+Down, two scrolls, then Shift+Up comes back to the same byte).
            let no_key = matches!(
                step,
                Walk::Width(_) | Walk::Scale(_) | Walk::LinkIndex | Walk::Scroll(_)
            );
            if !vertical_key && !twice_vertical && !no_key {
                run = None;
            }
            match *step {
                Walk::Key(_) if vertical_key && which == Which::Plain => {
                    let kept = synced.borrow().get(n).cloned().flatten();
                    if let Some((range, reversed)) = kept {
                        shell.update(|_, _, cx| plain.select_with_direction(range, reversed, cx));
                    }
                    if typed_after[n] {
                        shell.type_text("Q");
                    }
                }
                Walk::Key(key) if vertical_key => {
                    let before = drawn_now(pair, shell);
                    let (words_before, selection_before, reversed_before) =
                        pair.state(shell, which);
                    let head_before = if reversed_before {
                        selection_before.start
                    } else {
                        selection_before.end
                    };
                    shell.press(key);
                    let (_, selection, reversed) = pair.state(shell, which);
                    let head = if reversed {
                        selection.start
                    } else {
                        selection.end
                    };
                    {
                        let mut synced = synced.borrow_mut();
                        synced.resize(n + 1, None);
                        synced[n] = Some((selection.clone(), reversed));
                    }
                    let after = drawn_now(pair, shell);
                    // A check that cannot get its geometry fails.
                    let (Some(before), Some(after)) = (before, after) else {
                        return Err(format!(
                            "seed {seed}, step {n} ({step:?}): no drawn geometry for a vertical step"
                        ));
                    };
                    {
                        let vertical = VerticalStep {
                            key,
                            before: &before,
                            after: Some(&after),
                            head_before,
                            head,
                            selection_before,
                            words: &words_before,
                        };
                        check_v(&vertical, &mut run).map_err(|fault| {
                            format!(
                                "seed {seed}, step {n} ({step:?}), after {:?}: {fault}",
                                &steps[n.saturating_sub(6)..n]
                            )
                        })?;
                        counts.rule_v += 1;
                    }
                    // V5 on a sample: the next letter goes where the caret is drawn.
                    verticals += 1;
                    if verticals % 4 == 1 && selection.is_empty() {
                        typed_after[n] = true;
                        shell.type_text("Q");
                        let mut expected = words_before.clone();
                        expected.insert(head, 'Q');
                        let (now, _, _) = pair.state(shell, which);
                        if now != expected {
                            return Err(format!(
                                "seed {seed}, step {n} ({step:?}): V5: after {key} the letter went elsewhere than byte {head}: {now:?}"
                            ));
                        }
                        counts.typed_after += 1;
                        // The letter is an edit: it ends the run of Up and Down.
                        run = None;
                    }
                }
                // The page keys and a scroll move no caret: the plain editor takes no step.
                Walk::Key(key) if WALK_PAGES.contains(&key) && which == Which::Plain => {}
                Walk::Scroll(_) if which == Which::Plain => {}
                Walk::Scroll(pick) => {
                    shell.update(|_, _, cx| {
                        let scroll = pair.note.scroll(cx);
                        let lowest = f32::from(scroll.max_offset().y).max(1.0);
                        let y = (pick % 1000) as f32 / 1000.0 * lowest;
                        scroll.set_offset(gpui::point(px(0.0), -px(y)));
                        cx.refresh_windows();
                    });
                }
                Walk::Width(pick) => {
                    let width = CHANGE_WIDTHS[(pick % 3) as usize];
                    let moved = width - NOTE_WIDTH.get();
                    NOTE_WIDTH.with(|kept| kept.set(width));
                    PLAIN_WIDTH.with(|kept| kept.set(kept.get() + moved));
                    shell.update(|_, window, _| window.refresh());
                }
                Walk::Scale(pick) => {
                    let scale = CHANGE_SCALES[(pick % 3) as usize];
                    shell.update(move |_, window, _| window.set_scale_factor(scale));
                }
                Walk::LinkIndex if which == Which::Plain => {}
                Walk::LinkIndex => toggle_linked_note(shell),
                Walk::Figure(id) => {
                    let (words, selection, _) = pair.state(shell, which);
                    let at = match which {
                        Which::Note => {
                            // A paragraph's start a quarter of the note from the end farther
                            // from the caret: between the links, so it is neither the first
                            // nor the last Tab stop (whose rows are always built).
                            let quarter = if selection.end * 2 > words.len() {
                                words.len() / 4
                            } else {
                                words.len() * 3 / 4
                            };
                            let quarter =
                                splat_content_ui::note_editor::floor_boundary(&words, quarter);
                            let at = words[quarter..]
                                .find("\n\n")
                                .map_or(words.len(), |gap| quarter + gap + 2);
                            figure_at.resize(n + 1, None);
                            figure_at[n] = Some(at);
                            at
                        }
                        Which::Plain => figure_at.get(n).copied().flatten().unwrap_or(0),
                    };
                    let figure = change_figure(id);
                    let now = format!("{}{figure}{}", &words[..at], &words[at..]);
                    let caret = if at <= selection.end {
                        selection.end + figure.len()
                    } else {
                        selection.end
                    };
                    match which {
                        Which::Note => pair.own(shell, &now, caret),
                        Which::Plain => {
                            *pair.plain_words.borrow_mut() = now.clone();
                            shell.update(move |_, window, cx| {
                                plain.show_words(now, window, cx);
                                plain.set_caret(caret, cx);
                            });
                        }
                    }
                }
                Walk::Key(keys) | Walk::MarkKey(keys) => shell.press(keys),
                Walk::Type(letters) => shell.type_text(letters),
                Walk::Paste(words) => {
                    // The platform clipboard needs no frame before the key.
                    shell.inspect(|cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(words.to_owned()));
                    });
                    shell.press("ctrl-v");
                }
                Walk::Compose(letters) => shell.update(move |_, window, cx| match which {
                    Which::Note => note.compose(letters, window, cx),
                    Which::Plain => plain.compose(letters, window, cx),
                }),
                Walk::Commit(letters) => shell.update(move |_, window, cx| match which {
                    Which::Note => note.commit(letters, window, cx),
                    Which::Plain => plain.commit(letters, window, cx),
                }),
                Walk::Press(pick) => {
                    let words = pair.state(shell, which).0;
                    let at = splat_content_ui::note_editor::floor_boundary(
                        &words,
                        (pick % (words.len() as u64 + 1)) as usize,
                    );
                    walk_press(pair, shell, which, PressTarget::Byte(at), &mut landed, n)
                        .map_err(|fault| format!("seed {seed}, step {n} ({step:?}): {fault}"))?;
                }
                Walk::PressEnd(pick) => {
                    walk_press(
                        pair,
                        shell,
                        which,
                        PressTarget::RowEnd(pick),
                        &mut landed,
                        n,
                    )
                    .map_err(|fault| format!("seed {seed}, step {n} ({step:?}): {fault}"))?;
                }
                Walk::Burst(pick) => {
                    walk_burst(pair, shell, which, pick, &synced, n).map_err(|fault| {
                        format!(
                            "seed {seed}, step {n} ({step:?}), after {:?}: {fault}",
                            &steps[n.saturating_sub(4)..n]
                        )
                    })?;
                }
                Walk::Gesture(gesture, pick) => {
                    walk_gesture(pair, shell, which, (gesture, pick), &mut gestured, n).map_err(
                        |fault| {
                            format!(
                                "seed {seed}, step {n} ({step:?}) on {words:?}, after {:?}: {fault}",
                                &steps[n.saturating_sub(4)..n]
                            )
                        },
                    )?;
                }
                Walk::Drag(pick) => {
                    walk_drag(pair, shell, which, pick, &synced, n).map_err(|fault| {
                        format!(
                            "seed {seed}, step {n} ({step:?}), after {:?}: {fault}",
                            &steps[n.saturating_sub(4)..n]
                        )
                    })?;
                }
                Walk::Twice(key, letter) => {
                    // The note's move is checked by rule V against the drawn document before it
                    // (the same independent reading as a vertical key's): the plain editor then
                    // takes the place it checked, so a wrong place both share cannot pass.
                    let checked = (twice_vertical && which == Which::Note)
                        .then(|| {
                            let (words, selection, reversed) = pair.state(shell, which);
                            let head = if reversed { selection.start } else { selection.end };
                            drawn_now(pair, shell)
                                .map(|before| (before, words, selection, head))
                                .ok_or_else(|| {
                                    format!(
                                        "seed {seed}, step {n} ({step:?}): no drawn geometry for a vertical step"
                                    )
                                })
                        })
                        .transpose()?;
                    let input = shell.inspect(|cx| pair.input(which, cx));
                    let vertical = key == "down" || key == "up";
                    let kept = synced.borrow().get(n).cloned().flatten();
                    let kept_by_move = synced.clone();
                    shell.update(|_, window, cx| {
                        use gpui_component::input as library;
                        move_then_type(&input, letter, window, cx, |focus, window, cx| {
                            match (key, which) {
                                // Up and Down are rule V's: the plain editor takes the note's place.
                                (_, Which::Plain) if vertical => {
                                    if let Some((range, reversed)) = kept {
                                        input.update(cx, |input, cx| {
                                            input.set_selected_range_with_direction(
                                                range, reversed, cx,
                                            )
                                        });
                                    }
                                }
                                ("right", _) => {
                                    focus.dispatch_action(&library::MoveRight, window, cx)
                                }
                                ("left", _) => {
                                    focus.dispatch_action(&library::MoveLeft, window, cx)
                                }
                                ("down", _) => {
                                    focus.dispatch_action(&library::MoveDown, window, cx)
                                }
                                _ => focus.dispatch_action(&library::MoveUp, window, cx),
                            }
                            if which == Which::Note && vertical {
                                let read = pair.note.read(cx);
                                let mut synced = kept_by_move.borrow_mut();
                                synced.resize(n + 1, None);
                                synced[n] = Some((read.selection, read.reversed));
                            }
                        });
                    });
                    if let Some((before, words_before, selection_before, head_before)) = checked {
                        let Some(Some((selection, reversed))) = synced.borrow().get(n).cloned()
                        else {
                            return Err(format!(
                                "seed {seed}, step {n} ({step:?}): the move's place was not read"
                            ));
                        };
                        let head = if reversed {
                            selection.start
                        } else {
                            selection.end
                        };
                        let vertical = VerticalStep {
                            key,
                            before: &before,
                            after: None,
                            head_before,
                            head,
                            selection_before,
                            words: &words_before,
                        };
                        check_v(&vertical, &mut run).map_err(|fault| {
                            format!(
                                "seed {seed}, step {n} ({step:?}), after {:?}: {fault}",
                                &steps[n.saturating_sub(6)..n]
                            )
                        })?;
                        counts.rule_v += 1;
                    }
                    // The letter is an edit: it ends the run.
                    run = None;
                }
                Walk::TabAway => {
                    // The note's Escape, then Tab, leaves it (Tab alone nests a list item); the
                    // plain editor has no Escape action, so model its collapse at the
                    // active end from the plain editor's own selection before leaving.
                    match which {
                        Which::Note => shell.press("escape tab"),
                        Which::Plain => {
                            shell.update(|root, window, cx| {
                                let (range, reversed) = plain.selected(cx);
                                if !range.is_empty() {
                                    plain.set_caret(
                                        if reversed { range.start } else { range.end },
                                        cx,
                                    );
                                }
                                window.focus(&root.focus, cx);
                            });
                        }
                    }
                    shell.update(move |_, window, cx| match which {
                        Which::Note => note.focus(window, cx),
                        Which::Plain => plain.focus(window, cx),
                    });
                }
                Walk::ListEnter(pick) => {
                    let words = pair.state(shell, which).0;
                    let ends = marked_line_ends(&words);
                    if !ends.is_empty() {
                        let caret = ends[(pick % ends.len() as u64) as usize];
                        shell.update(move |_, window, cx| match which {
                            Which::Note => note.set_caret(caret, window, cx),
                            Which::Plain => plain.set_caret(caret, cx),
                        });
                    }
                    shell.press("enter");
                }
                Walk::OwnWrite(pick) | Walk::Load(pick) => {
                    let words = pair.state(shell, which).0;
                    let at = splat_content_ui::note_editor::floor_boundary(
                        &words,
                        (pick % (words.len() as u64 + 1)) as usize,
                    );
                    let now = format!("{}Moss {}", &words[..at], &words[at..]);
                    let caret = at + "Moss ".len();
                    // The caller's copy holds the words it writes, as a page's draft does.
                    if which == Which::Plain {
                        *pair.plain_words.borrow_mut() = now.clone();
                    }
                    if matches!(step, Walk::Load(_)) {
                        match which {
                            Which::Note => pair.other_words(shell, &now),
                            Which::Plain => {
                                let words = now.clone();
                                shell.update(move |_, window, cx| {
                                    plain.show_other_words(words, window, cx)
                                });
                            }
                        }
                        let (note, plain) = (pair.note.clone(), pair.plain.clone());
                        shell.update(move |_, window, cx| match which {
                            Which::Note => note.set_caret(caret, window, cx),
                            Which::Plain => plain.set_caret(caret, cx),
                        });
                    } else {
                        match which {
                            Which::Note => pair.own(shell, &now, caret),
                            Which::Plain => {
                                let words = now.clone();
                                shell.update(move |_, window, cx| {
                                    plain.show_words(words, window, cx);
                                    plain.set_caret(caret, cx);
                                });
                            }
                        }
                    }
                }
            }
            // Marked letters are the input method's until a commit or a move: compared as they
            // would be committed where they are.
            if matches!(step, Walk::Compose(_)) {
                states.push(Some(composed_state(pair, shell, which)));
                continue;
            }
            let state = pair.state(shell, which);
            // Issue 982: after the frame settles, every kept height is its row's laid out
            // afresh (`placed::Heights`): the document is as tall as its rows laid out alone.
            if which == Which::Note && LONG_WALK.get() {
                use crate::gui::kit::markdown::{CHECK_EVERY_ROW, LAST_PLACED};
                CHECK_EVERY_ROW.set(true);
                shell.settle();
                CHECK_EVERY_ROW.set(false);
                let placed = LAST_PLACED
                    .with(|last| last.borrow().clone())
                    .expect("the note was placed");
                let fresh = placed.fresh.expect("every row laid out afresh");
                if (placed.bounds.size.height - fresh).abs() >= px(0.5) {
                    return Err(format!(
                        "seed {seed}, step {n} ({step:?}), after {:?}: the document is {:?} tall, its rows laid out afresh {fresh:?}",
                        &steps[n.saturating_sub(6)..n],
                        placed.bounds.size.height
                    ));
                }
                counts.heights += 1;
            }
            if which == Which::Note {
                let what = format_args!("seed {seed}, step {n} ({step:?}) of {steps:?}");
                assert!(
                    state.0.is_char_boundary(state.1.start)
                        && state.0.is_char_boundary(state.1.end),
                    "{what}: the selection is on character boundaries"
                );
                pair.consistent(shell, what);
            }
            states.push(Some(state));
        }
        pair.only.set(None);
        seen.push(states);
    }
    for (n, (note, plain)) in seen[0].iter().zip(&seen[1]).enumerate() {
        if let Some(Some(Gestured {
            fault: Some(fault), ..
        })) = gestured.get(n)
        {
            return Err(format!(
                "seed {seed}, step {n} ({:?}) on {words:?}, after {:?}: {fault}",
                steps[n],
                &steps[n.saturating_sub(4)..n]
            ));
        }
        if note != plain {
            return Err(format!(
                "seed {seed}, step {n} ({:?}) from {start}, after {:?}: the note editor gave {note:?}, the plain editor {plain:?}",
                steps[n],
                &steps[n.saturating_sub(6)..n]
            ));
        }
        if note.is_some() {
            counts.plain += 1;
        }
        let after_compose = n > 0 && matches!(steps[n - 1], Walk::Compose(_));
        steps[n].count(&mut counts.kinds, after_compose);
        match steps[n] {
            Walk::Compose(_) => counts.composed += 1,
            Walk::Twice(..) => counts.twice += 1,
            _ => {}
        }
    }
    Ok(counts)
}

/// Every seed's walk, then one failure naming each seed that disagreed.
fn walk_seeds(
    pair: &Pair,
    shell: &mut Shell,
    forms: &[String; 2],
    seeds: impl Iterator<Item = u64>,
    vertical: bool,
) -> WalkCounts {
    let walk = if vertical {
        WalkOf::Plain
    } else {
        WalkOf::Markup
    };
    walk_seeds_with(pair, shell, forms, seeds, walk, |seed| {
        walk_steps(seed, WALK_LENGTH, vertical)
    })
}

/// Which walk a count is of: its floors (`StepCounts::short`).
#[derive(Clone, Copy)]
enum WalkOf {
    Plain = 0,
    Markup = 1,
    /// Issue 982's walk on a long note.
    Long = 2,
    /// Issue 982's walk of changes on a long note with links and figures.
    Changes = 3,
    /// The drag seeds: only their drags and bursts have a floor.
    Drag = 4,
    /// The gesture walk: only its gestures have a floor.
    Gesture = 5,
}

/// The long walk's floors: keys, letters, presses, presses at a row's end, scrolls, page keys,
/// rule V checks and height checks, about four fifths of what its seeds give.
const LONG_FLOOR: [usize; 8] = [320, 65, 38, 29, 60, 65, 180, 570];

/// The walk of changes' floors: keys, letters, scrolls, page keys, widths, display scales,
/// figures, link index loads, rule V checks and height checks, about four fifths of what its
/// seeds give.
const CHANGE_FLOOR: [usize; 10] = [160, 35, 36, 29, 28, 34, 32, 30, 64, 384];

/// Every seed's walk of the steps `steps` gives it, then one failure naming each seed that
/// disagreed; the steps counted by kind.
fn walk_seeds_with(
    pair: &Pair,
    shell: &mut Shell,
    forms: &[String; 2],
    seeds: impl Iterator<Item = u64>,
    walk: WalkOf,
    steps: impl Fn(u64) -> Vec<Walk>,
) -> WalkCounts {
    let mut counts = WalkCounts::default();
    let mut walks = 0;
    let failed: Vec<String> = seeds
        .filter_map(|seed| {
            let words = &forms[(seed % 2) as usize];
            walks += 1;
            match random_walk(pair, shell, words, seed, &steps(seed)) {
                Ok(walked) => {
                    counts += walked;
                    None
                }
                Err(fault) => Some(fault),
            }
        })
        .collect();
    eprintln!("walk of {walks} seeds compared: {counts:?}");
    assert!(
        failed.is_empty(),
        "the note editor and the plain editor agree on every seed:\n{}",
        failed.join("\n")
    );
    let mut short = counts.kinds.short(walk);
    let rule_v = [0, 0, LONG_FLOOR[6], CHANGE_FLOOR[8], 0, 0][walk as usize];
    if counts.rule_v < rule_v {
        short.push(format!("rule V: {} checks, floor {rule_v}", counts.rule_v));
    }
    let heights = [0, 0, LONG_FLOOR[7], CHANGE_FLOOR[9], 0, 0][walk as usize];
    if counts.heights < heights {
        short.push(format!(
            "heights: {} checks, floor {heights}",
            counts.heights
        ));
    }
    assert!(
        short.is_empty(),
        "each kind of step ran at least its floor: {short:#?}"
    );
    counts
}

/// The walk's seeds: each failed once while the walk was built, and is kept as a fixed case.
const WALK_SEEDS: std::ops::Range<u64> = 1..23;
const WALK_LENGTH: usize = 150;
/// The drag seeds (`walk_drag_steps`) and their length.
const WALK_DRAG_SEEDS: std::ops::Range<u64> = 1..9;
const WALK_DRAG_LENGTH: usize = 60;
/// The bursts the drag seeds must run (`StepCounts::short`): about four fifths of what they
/// give.
const BURST_FLOOR: usize = 65;

/// S8 on words with no markup, in both forms (the seed picks the form): every step agrees,
/// Up and Down too.
#[test]
fn a_random_walk_on_plain_words_agrees_with_the_plain_editor() {
    let mut shell = editor_shell("gpui-note-editor-walk-plain");
    let pair = show(&mut shell, PLAIN_NOTE);
    pair.reset_note_at(&mut shell, PLAIN_NOTE, 0);
    pair.match_plain_wrap(&mut shell);
    let forms = forms_of(PLAIN_NOTE);
    walk_seeds(&pair, &mut shell, &forms, WALK_SEEDS, true);
}

/// Rule 1 of the pointer: each gesture inside the open block gives what the library text area
/// gives, on notes of their own (`gesture_seeds`), and the review's cases of it. The window is
/// tall enough to show both editors whole: a press outside the window reaches neither.
#[test]
fn gestures_in_the_open_block_agree_with_the_plain_editor() {
    let mut shell = Shell::with_size(
        "gpui-note-editor-gestures",
        Seed::Empty,
        gpui::size(px(1200.0), px(1300.0)),
    );
    shell.update(|root, _, _| root.pages.reader.isolated = true);
    let pair = show(&mut shell, PLAIN_NOTE);
    pair.reset_note_at(&mut shell, PLAIN_NOTE, 0);
    pair.match_plain_wrap(&mut shell);
    gesture_seeds(&pair, &mut shell);
    a_double_press_in_a_price(&mut shell);
    a_held_double_press_keeps_its_word(&mut shell);
    a_drag_right_of_a_wrapped_row(&mut shell);
}

/// S8 on the markup fixture, in both forms: every step but Up and Down agrees (a drawn
/// block lays its words out apart from its source, so a row's column differs).
#[test]
fn a_random_walk_on_markup_agrees_with_the_plain_editor() {
    let mut shell = editor_shell("gpui-note-editor-walk-markup");
    let pair = show_source(&mut shell, NOTE);
    let forms = forms();
    walk_seeds(&pair, &mut shell, &forms, WALK_SEEDS, false);
}

/// Issue 982, S8 on a long note of plain words, in a stream of its own: scrolls and the page
/// keys between the steps, so Up, Down and presses start from rows placed late or a caret off
/// screen. Every step agrees with the plain editor, and rule V checks every Up and Down.
#[test]
fn a_random_walk_on_a_long_note_agrees_with_the_plain_editor() {
    let mut shell = Shell::new("gpui-note-editor-walk-long", Seed::Campaign);
    shell.update(|root, _, _| root.pages.reader.isolated = true);
    let long: String = (0..120)
        .map(|n| {
            format!(
                "Plain words on row {n} run long enough to wrap once or twice in the column.\n\n"
            )
        })
        .collect();
    let pair = show_source(&mut shell, &long);
    pair.reset_note_at(&mut shell, &long, 0);
    pair.match_plain_wrap(&mut shell);
    LONG_WALK.set(true);
    let counts = walk_seeds_with(
        &pair,
        &mut shell,
        &[long.clone(), long.clone()],
        [100, 101, 102, 103, 104, 105, 106].into_iter(),
        WalkOf::Long,
        |seed| long_walk_steps(seed, 120),
    );
    eprintln!("the long walk: {counts:?}");
    // The walk of changes, on seeds of its own: a long note whose links name a note that its
    // steps write and remove, and the figures its steps write, each an image never drawn.
    let linked: String = (0..120)
        .map(|n| {
            if n % 10 == 3 {
                format!("Plain words on row {n} lead to [[{CHANGE_LINKED}]] across the water.\n\n")
            } else {
                format!(
                    "Plain words on row {n} run long enough to wrap once or twice in the column.\n\n"
                )
            }
        })
        .collect();
    let seeds = 200..206;
    let folder = campaign_path(&mut shell);
    std::fs::create_dir_all(folder.join("Figures")).unwrap();
    let mut links = serde_json::Map::new();
    for id in seeds
        .clone()
        .flat_map(|seed| change_walk_steps(seed, 80))
        .filter_map(|step| match step {
            Walk::Figure(id) => Some(id),
            _ => None,
        })
    {
        image::DynamicImage::new_rgb8(300, 80 + (id % 7) as u32 * 30)
            .save(folder.join(format!("Figures/f{id}.png")))
            .unwrap();
        links.insert(
            format!("https://a/f{id}.png"),
            format!("Figures/f{id}.png").into(),
        );
    }
    std::fs::write(
        folder.join(splat::content::art::ART_FILE),
        format!(
            "```json\n{}\n```\n",
            serde_json::json!({"splat_art": 1, "links": links})
        ),
    )
    .unwrap();
    let art = std::sync::Arc::new(splat::content::art::ArtIndex::load([folder.as_path()]));
    shell.update(move |root, _, _| crate::art::use_index(&root.ctx, art));
    let scale = shell.read_window(|window, _| window.scale_factor());
    CHANGE_WALK.with(|walk| {
        walk.set(Some((NOTE_WIDTH.get(), PLAIN_WIDTH.get(), scale)));
    });
    let changes = walk_seeds_with(
        &pair,
        &mut shell,
        &[linked.clone(), linked],
        seeds,
        WalkOf::Changes,
        |seed| change_walk_steps(seed, 80),
    );
    eprintln!("the walk of changes: {changes:?}");
    if let Some((note_width, plain_width, scale)) = CHANGE_WALK.with(|walk| walk.take()) {
        NOTE_WIDTH.with(|width| width.set(note_width));
        PLAIN_WIDTH.with(|width| width.set(plain_width));
        shell.update(move |_, window, _| window.set_scale_factor(scale));
    }
    LONG_WALK.set(false);
}

/// K3: a walk from the note's start to its end and back, with Down and Up, then Right and
/// Left: the words stay byte for byte, `on_change` never fires, and each block opens as the
/// caret enters it and is drawn again as it leaves. Down, and Up back, visit each segment once
/// in order. On both forms of the fixture and of the quote note.
#[test]
fn walking_the_note_changes_no_byte() {
    let mut shell = editor_shell("gpui-note-editor-walk");
    // A single arrow crosses a displayed letter even beside one or more hidden
    // marks. Check both directions in the actual field, independently of the map.
    let source = "A **bold** [link](gate.md) and *slant*.";
    let visible = "A bold link and slant.";
    let pair = show_note(&mut shell, source);
    pair.reset_note_at(&mut shell, source, 0);
    for (step, key) in (1..=visible.len())
        .map(|i| (i, "right"))
        .chain((0..visible.len()).rev().map(|i| (i, "left")))
    {
        shell.press(key);
        shell.inspect(|cx| {
            let input = pair.note.input(cx);
            assert_eq!(input.read(cx).value().as_ref(), visible);
            assert_eq!(input.read(cx).selected_range(), step..step, "after {key}");
        });
    }
    assert_eq!(pair.note_text(&mut shell), source);
    assert_eq!(pair.note_selection(&mut shell), 0..0);
    assert_eq!(pair.changes.get(), 0);
    // One vertical key from the caret where it is, checked by rule V against the drawn document
    // before and after it (a run carried from the step before when `run` holds one).
    let step =
        |pair: &Pair, shell: &mut Shell, key: &'static str, run: &mut Option<VerticalRun>| {
            let before = drawn_now(pair, shell).expect("the drawn document before the key");
            let (words, selection, reversed) = pair.state(shell, Which::Note);
            let head_before = if reversed {
                selection.start
            } else {
                selection.end
            };
            let selection_before = selection.clone();
            shell.press(key);
            let (now, selection, reversed) = pair.state(shell, Which::Note);
            let head = if reversed {
                selection.start
            } else {
                selection.end
            };
            let after = drawn_now(pair, shell).expect("the drawn document after the key");
            let checked = check_v(
                &VerticalStep {
                    key,
                    before: &before,
                    after: Some(&after),
                    head_before,
                    head,
                    selection_before,
                    words: &words,
                },
                run,
            );
            assert_eq!(now, words, "{key} changed no byte");
            (head, selection, checked)
        };
    let pair = show_source(&mut shell, "Alder");
    pair.only.set(Some(Which::Note));
    let mut wrong = Vec::new();
    // Every block kind as the neighbour, both ways, with and without Shift: the move ends in
    // the block, by rule V.
    let folder = tempfile::tempdir().unwrap();
    let image_path = folder.path().join("fen.png");
    image::DynamicImage::new_rgb8(24, 24)
        .save(&image_path)
        .unwrap();
    let figure = format!("[map](splat-file:{})", image_path.display());
    for block in [
        "| Ford | Fen |\n| --- | --- |\n| Oak | Fir |",
        "```\nreed\n```",
        figure.as_str(),
        "<!-- splat:check journey=j-9 -->",
        "<!-- reed\nfen -->",
    ] {
        let words = format!("# Alder\n{block}\n# Birch");
        let begin = words.find(block).unwrap();
        let end = begin + block.len();
        for (key, from) in [
            ("down", 3),
            ("shift-down", 3),
            ("up", end + 4),
            ("shift-up", end + 4),
        ] {
            pair.reset_note_at(&mut shell, &words, from);
            let (head, selection, checked) = step(&pair, &mut shell, key, &mut None);
            if let Err(reason) = checked {
                wrong.push(format!("{key} next to {block:?}: {reason}"));
            }
            if !(begin..=end).contains(&head)
                || (key.starts_with("shift") && !selection.contains(&from) && selection.end != from)
            {
                wrong.push(format!(
                    "{key} next to {block:?} went to {head} from {from}"
                ));
            }
        }
    }
    // A wide starting column above a wrapped line whose first word ends well before it: the
    // move takes the wrapped row's last stop.
    let words = format!("{}\nash {} end", "W".repeat(23), "m".repeat(110));
    let from = words.find('\n').unwrap();
    pair.reset_note_at(&mut shell, &words, from);
    let after_space = words.find("ash ").unwrap() + 4;
    let geometry = drawn_now(&pair, &mut shell).unwrap();
    let (goal, _, _) = stop_of(&geometry, from, true).unwrap();
    let (_, _, row) = stop_of(&geometry, from + 1, false).unwrap();
    assert_ne!(
        row,
        stop_of(&geometry, after_space, false).unwrap().2,
        "the long word starts on a new row"
    );
    let allowed: Vec<_> = geometry
        .stops
        .iter()
        .filter(|stop| stop.3 == row && stop.0 < after_space)
        .collect();
    let end = allowed
        .iter()
        .max_by(|a, b| f32::from(a.1).total_cmp(&f32::from(b.1)))
        .unwrap();
    assert!(goal > end.1, "the start x reaches past the wrapped row");
    shell.press("down");
    let at = pair.note_selection(&mut shell).end;
    if at != end.0 {
        wrong.push(format!("far wrap landed at {at}, expected {}", end.0));
    }
    // V6 from a mark (walk seeds 8 and 14). A list item's mark stays in its own
    // column. The heading closes when Shift+Up leaves it. Shift+Down returns to
    // the # in Source and to the first visible letter in Formatted.
    // V6 over V3 on a row drawn anew (drag walk seed 8): a selection over a quote's two blocks
    // opens both, so a quote line's first letter is drawn after its `> `; Down from there takes
    // the next line's end, and the first block closes. Shift+Up comes back to that letter,
    // where the row's next letter is now nearer the run's x.
    let quote = "# Road\n\n> Tea at noon\n> ";
    let heading = "Quill\n# Ash road\nThe end";
    for (source, words, from, back, keys) in [
        (
            true,
            "- [ ] Pay the ferryman\n- [x] Feed the horses",
            1..1,
            6,
            &["down", "up"][..],
        ),
        (true, heading, 5..6, 6, &["shift-up", "shift-down"]),
        (
            true,
            quote,
            quote.len() - 1..quote.len(),
            quote.find("Tea").unwrap(),
            &["shift-down", "shift-up", "down", "shift-up"],
        ),
        (false, heading, 5..6, 8, &["shift-up", "shift-down"]),
    ] {
        if shell.inspect(|cx| pair.note.is_source(cx)) != source {
            shell.update(|_, window, cx| pair.note.toggle_source(window, cx));
        }
        pair.reset(&mut shell, Which::Note, words, from.clone(), false);
        let mut run = None;
        for &key in keys {
            if let (_, _, Err(reason)) = step(&pair, &mut shell, key, &mut run) {
                wrong.push(format!("{key} in {words:?}: {reason}"));
            }
        }
        let head = {
            let (_, selection, reversed) = pair.state(&mut shell, Which::Note);
            if reversed {
                selection.start
            } else {
                selection.end
            }
        };
        if head != back {
            wrong.push(format!(
                "{keys:?} in {words:?} from {from:?} came back to {head}, not {back}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    for form in forms()
        .into_iter()
        .chain(forms_of(QUOTE_NOTE))
        .chain(QUOTE_CASES.map(str::to_owned))
    {
        let pair = show_source(&mut shell, &form);
        pair.only.set(Some(Which::Note));
        pair.reset_note_at(&mut shell, &form, 0);
        let changes = pair.changes.get();
        let caret = |shell: &mut Shell| pair.note_selection(shell).end;
        for (forward, backward, limit) in [("down", "up", 80), ("right", "left", form.len() + 4)] {
            let mut last = caret(&mut shell);
            let mut steps = 0;
            let segments = segments(&form);
            let segment_of = |at: usize| segments.iter().rposition(|s| s.text.start <= at).unwrap();
            let mut visited = vec![0];
            while last < form.len() {
                shell.press(forward);
                let now = caret(&mut shell);
                // Down on the last line stays there, as in the plain editor.
                if forward == "down" && now == last && !form[last..].contains('\n') {
                    break;
                }
                if forward == "down" {
                    visited.push(segment_of(now));
                }
                assert!(now > last, "{forward} moved on from {last} in {form:?}");
                pair.consistent(&mut shell, forward);
                last = now;
                steps += 1;
                assert!(steps < limit, "{forward} reached the end");
            }
            let mut back = vec![segment_of(last)];
            while last > 0 {
                shell.press(backward);
                let now = caret(&mut shell);
                // Up on the first line keeps its column, as in the plain editor.
                if backward == "up" && now == last && !form[..last].contains('\n') {
                    break;
                }
                assert!(
                    now < last,
                    "{backward} moved back from {last} to {now} in {form:?}"
                );
                pair.consistent(&mut shell, backward);
                back.push(segment_of(now));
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
                back.dedup();
                assert_eq!(
                    back,
                    (0..segments.len()).rev().collect::<Vec<_>>(),
                    "Up visits each segment once in {form:?}"
                );
            }
            assert_eq!(pair.note_text(&mut shell), form, "no byte changed");
        }
        assert_eq!(pair.changes.get(), changes, "on_change never fired");
    }
}

/// K4: Undo across blocks gives back each block's bytes and puts the caret back, opening its
/// block; Redo goes forward. A program's own write is one step; after words from elsewhere
/// Ctrl+Z does nothing.
#[test]
fn undo_goes_back_across_blocks() {
    let mut shell = Shell::new("gpui-note-editor-undo", Seed::Empty);
    let pair = show(&mut shell, NOTE);
    let a = NOTE.find("Tonight").unwrap() + 7;
    pair.reset_note_at(&mut shell, NOTE, a);
    shell.type_text("!");
    let c = NOTE.find("Feed").unwrap() + 1;
    // The typed `!` moved C on by a byte.
    pair.note.set_caret_now(&mut shell, c + 1);
    shell.type_text("Q");
    let typed = pair.note_text(&mut shell);
    assert_eq!(
        typed,
        format!("{}!{}Q{}", &NOTE[..a], &NOTE[a..c], &NOTE[c..])
    );
    shell.press("ctrl-z");
    assert_eq!(
        pair.note_text(&mut shell),
        format!("{}!{}", &NOTE[..a], &NOTE[a..])
    );
    shell.press("ctrl-z");
    let (words, selection, _) = pair.state(&mut shell, Which::Note);
    assert_eq!(words, NOTE, "both blocks are back");
    assert_eq!(selection, a..a, "the caret is back in A");
    let open = pair.open_text(&mut shell);
    assert_eq!(open, "## Tonight", "A is open");
    assert_eq!(
        shell.inspect(|cx| pair.note.input(cx).read(cx).value().to_string()),
        "Tonight",
        "Undo shows the heading without its marks"
    );
    shell.press("ctrl-e");
    pair.consistent(&mut shell, "after Undo");
    shell.press("ctrl-e");
    assert_eq!(*pair.note_words.borrow(), NOTE, "Undo told the caller");
    shell.press("ctrl-y ctrl-y");
    assert_eq!(pair.note_text(&mut shell), typed, "Redo went forward");
    // The program's own write is one step that Ctrl+Z takes back.
    let written = format!("{typed}Ash.\n");
    pair.own(&mut shell, &written, written.len());
    assert_eq!(pair.note_text(&mut shell), written);
    shell.press("ctrl-z");
    assert_eq!(
        pair.note_text(&mut shell),
        typed,
        "Ctrl+Z took back the write"
    );
    // Words from elsewhere end the history.
    pair.other_words(&mut shell, "From disk.\n");
    shell.press("ctrl-z");
    assert_eq!(pair.note_text(&mut shell), "From disk.\n");
    // R8: an own write states its selection; Undo and Redo put the words and the caret back.
    pair.reset_note_at(&mut shell, "Raven.", 5);
    pair.own(&mut shell, "Raven[[Lake]].", 13);
    shell.update(|_, window, cx| pair.note.focus(window, cx));
    let written = pair.state(&mut shell, Which::Note);
    assert_eq!(written.1, 13..13, "the write left its caret");
    shell.press("ctrl-z ctrl-y");
    assert_eq!(
        pair.state(&mut shell, Which::Note),
        written,
        "Redo gave back the words and the caret"
    );
    // S5: a task box is the note's own control. After a press on it the keyboard is the
    // note's, and Ctrl+Z takes the tick back.
    let words = "Birch\n\n- [ ] Count leaves";
    pair.reset_note_at(&mut shell, words, 2);
    shell.click("Open task: Count leaves");
    assert!(pair.note_words.borrow().contains("[x]"));
    shell.press("ctrl-z");
    assert_eq!(
        *pair.note_words.borrow(),
        words,
        "Undo after ticking the task"
    );
    // Sync already checked this box. The old checkbox is still on screen.
    pair.reset_note_at(&mut shell, words, 2);
    let synced = words.replace("[ ]", "[x]");
    {
        let mut draft = pair.draft.borrow_mut();
        let TestDraft { words, versions } = &mut *draft;
        versions.reset(words, &synced);
    }
    shell.click("Open task: Count leaves");
    assert_eq!(
        pair.draft.borrow().words,
        synced,
        "the box is still valid Markdown"
    );
    // Issue 984, in both editors: Enter goes on with a task list and ends it on the empty
    // item, Ctrl+B and Ctrl+I put marks around a selection, and each key is one Undo step that
    // gives back the words and the selection from before it. The letters typed before a key are
    // a step of their own.
    let words = "Birch\n\n- [x] Count";
    let typed = "Birch\n\n- [x] Count oaks";
    let at = |n: usize| n..n;
    for which in [Which::Note, Which::Plain] {
        pair.reset(&mut shell, which, words, at(words.len()), false);
        shell.type_text(" oaks");
        shell.press("enter");
        let next = format!("{typed}\n- [ ] ");
        let went_on = (next.clone(), at(next.len()), false);
        assert_eq!(
            pair.state(&mut shell, which),
            went_on,
            "{which:?}: Enter makes the next task, its box empty"
        );
        shell.press("enter");
        let ended = format!("{typed}\n");
        assert_eq!(
            pair.state(&mut shell, which),
            (ended.clone(), at(ended.len()), false),
            "{which:?}: Enter on the empty task ends the list"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which),
            went_on,
            "{which:?}: one Ctrl+Z takes back the list's end"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which),
            (typed.to_owned(), at(typed.len()), false),
            "{which:?}: one Ctrl+Z takes back the next task"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which).0,
            words,
            "{which:?}: the letters typed before are a step of their own"
        );
        // A5: Shift+Enter is a plain line break, in a list too.
        pair.reset(&mut shell, which, typed, at(typed.len()), false);
        shell.press("shift-enter");
        let broken = format!("{typed}\n");
        assert_eq!(
            pair.state(&mut shell, which),
            (broken.clone(), at(broken.len()), false),
            "{which:?}: Shift+Enter is a plain line break"
        );
        let count = words.find("Count").unwrap();
        pair.reset(&mut shell, which, words, count..count + 5, true);
        shell.press("ctrl-b");
        let strong = words.replace("Count", "**Count**");
        assert_eq!(
            pair.state(&mut shell, which),
            (strong.clone(), count + 2..count + 7, true),
            "{which:?}: Ctrl+B puts strong marks around the selection, which stays on its words"
        );
        shell.press("ctrl-i");
        assert_eq!(
            pair.state(&mut shell, which),
            (
                words.replace("Count", "***Count***"),
                count + 3..count + 8,
                true
            ),
            "{which:?}: Ctrl+I adds emphasis to strong words"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which),
            (strong.clone(), count + 2..count + 7, true),
            "{which:?}: one Ctrl+Z takes back the emphasis"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which),
            (words.to_owned(), count..count + 5, true),
            "{which:?}: one Ctrl+Z takes back the strong marks"
        );
        // Ctrl+Shift+Z is Redo, as Ctrl+Y is (the plain field's Redo puts the caret at the end
        // of what it puts back, a known limit).
        shell.press("ctrl-shift-z");
        let redone = pair.state(&mut shell, which);
        assert_eq!(
            redone.0, strong,
            "{which:?}: Ctrl+Shift+Z gives the strong marks back"
        );
        if which == Which::Note {
            assert_eq!(redone, (strong.clone(), count + 2..count + 7, true));
        }
        // A URL pasted over selected words makes them a link, one Ctrl+Z takes it back;
        // Ctrl+Shift+V puts the URL in as text.
        let url = "https://example.com/gate";
        shell.update(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
                url.to_owned(),
                format!("<a href=\"{url}\">{url}</a>"),
            ));
        });
        pair.reset(&mut shell, which, words, count..count + 5, true);
        shell.press("ctrl-v");
        let linked = words.replace("Count", &format!("[Count]({url})"));
        let end = count + "[Count]()".len() + url.len();
        assert_eq!(
            pair.state(&mut shell, which),
            (linked, end..end, false),
            "{which:?}: a URL pasted over words links them"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which).0,
            words,
            "{which:?}: one Ctrl+Z takes the link back"
        );
        pair.reset(&mut shell, which, words, count..count + 5, true);
        shell.press("ctrl-shift-v");
        let pasted = words.replace("Count", url);
        assert_eq!(
            pair.state(&mut shell, which).0,
            pasted,
            "{which:?}: Ctrl+Shift+V pastes the URL as text"
        );
        let plain = "Gate\n\nVisit the gate or ask a keeper.";
        let html = concat!(
            "<h2>Gate</h2><p>Visit <strong>the gate</strong> or ",
            "<a href=\"https://example.com/keeper\">ask a keeper</a>.</p>",
            "<ul><li>Knock</li></ul>",
            "<table><tr><th>Time</th></tr><tr><td>Dusk</td></tr></table>",
        );
        let put_rich = |shell: &mut Shell| {
            shell.update(|_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
                    plain.to_owned(),
                    html.to_owned(),
                ));
            });
            pair.reset(&mut *shell, which, words, 0..words.len(), false);
        };
        put_rich(&mut shell);
        shell.press("ctrl-v");
        let rich = pair.state(&mut shell, which).0;
        let mut has_list = false;
        let mut has_table = false;
        for (event, _) in splat_content::content::source_events(&rich) {
            match event {
                pulldown_cmark::Event::Start(pulldown_cmark::Tag::List(None)) => has_list = true,
                pulldown_cmark::Event::Start(pulldown_cmark::Tag::Table(_)) => has_table = true,
                _ => {}
            }
        }
        assert!(
            rich.starts_with("## Gate\n\n")
                && rich.contains("**the gate**")
                && rich.contains("[ask a keeper](https://example.com/keeper)")
                && rich.contains("Knock")
                && has_list
                && has_table,
            "{which:?}: Ctrl+V preserves rich formatting: {rich:?}"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which).0,
            words,
            "{which:?}: one Undo takes back the rich paste"
        );
        put_rich(&mut shell);
        shell.press("ctrl-shift-v");
        assert_eq!(
            pair.state(&mut shell, which).0,
            plain,
            "{which:?}: plain paste uses the text offer"
        );
        pair.reset(&mut shell, which, "Birch", at(5), false);
        shell.type_text(" and ");
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
                "Oak".to_owned(),
                "<b>Oak</b>".to_owned(),
            ));
        });
        shell.press("ctrl-v");
        shell.type_text(".");
        shell.press("ctrl-z");
        assert_eq!(pair.state(&mut shell, which).0, "Birch and **Oak**");
        shell.press("ctrl-z");
        assert_eq!(pair.state(&mut shell, which).0, "Birch and ");
        // Tab nests a list item under the item above it and Shift+Tab moves it out, each one
        // Undo step, the caret on its words; Ctrl+] and Ctrl+[ do the same. Where the item cannot
        // move, Tab keeps the keyboard and changes nothing; Escape, then Tab, moves it on.
        let has_keyboard = |shell: &mut Shell| {
            shell.read_window(|window, cx| match which {
                Which::Note => pair.note.focused(window, cx),
                Which::Plain => pair.plain.focused(window, cx),
            })
        };
        let (flat, nested) = ("- ash\n- birch", "- ash\n  - birch");
        pair.reset(&mut shell, which, flat, at(9), false);
        shell.press("tab");
        assert_eq!(
            pair.state(&mut shell, which),
            (nested.to_owned(), at(11), false),
            "{which:?}: Tab nests the item"
        );
        shell.press("tab");
        assert_eq!(
            (pair.state(&mut shell, which).0, has_keyboard(&mut shell)),
            (nested.to_owned(), true),
            "{which:?}: Tab on an item that cannot go deeper keeps the keyboard"
        );
        shell.press("shift-tab");
        assert_eq!(
            pair.state(&mut shell, which),
            (flat.to_owned(), at(9), false),
            "{which:?}: Shift+Tab moves it out"
        );
        shell.press("ctrl-z");
        assert_eq!(
            pair.state(&mut shell, which).0,
            nested,
            "{which:?}: one Ctrl+Z takes back the move out"
        );
        shell.press("ctrl-[");
        assert_eq!(pair.state(&mut shell, which).0, flat, "{which:?}: Ctrl+[");
        shell.press("ctrl-]");
        assert_eq!(pair.state(&mut shell, which).0, nested, "{which:?}: Ctrl+]");
        shell.press("escape tab");
        assert_eq!(
            (pair.state(&mut shell, which).0, has_keyboard(&mut shell)),
            (nested.to_owned(), false),
            "{which:?}: Escape, then Tab, moves the keyboard on"
        );
        // Any key after Escape closes the way out, also where the caret comes back: Tab
        // nests again.
        pair.reset(&mut shell, which, flat, at(9), false);
        shell.press("escape left right tab");
        assert_eq!(
            (pair.state(&mut shell, which), has_keyboard(&mut shell)),
            ((nested.to_owned(), at(11), false), true),
            "{which:?}: Escape, Left, Right, Tab nests the item"
        );
        // Where no item can move, Ctrl+] and Ctrl+[ change nothing; during a composition
        // neither does Ctrl+], and the composition goes on.
        for key in ["ctrl-]", "ctrl-["] {
            pair.reset(&mut shell, which, "- ash", at(5), false);
            shell.press(key);
            assert_eq!(
                pair.state(&mut shell, which).0,
                "- ash",
                "{which:?}: {key} on a first item"
            );
        }
        pair.reset(&mut shell, which, flat, at(13), false);
        let (note, plain) = (pair.note.clone(), pair.plain.clone());
        let input = shell.update(move |_, window, cx| match which {
            Which::Note => {
                note.compose("ふ", window, cx);
                note.input(cx)
            }
            Which::Plain => {
                plain.compose("ふ", window, cx);
                plain.input()
            }
        });
        shell.press("ctrl-]");
        let held = input.clone();
        let marked = shell.update(move |_, window, cx| {
            use gpui::EntityInputHandler as _;
            held.update(cx, |input, cx| {
                input.marked_text_range(window, cx).is_some()
            })
        });
        assert!(marked, "{which:?}: Ctrl+] leaves the composition marked");
        assert!(
            pair.state(&mut shell, which).0.starts_with(flat),
            "{which:?}: Ctrl+] during a composition moves nothing"
        );
        // Tab ends the composition, its letter where it was composed, then nests the item.
        shell.press("tab");
        assert_eq!(
            pair.state(&mut shell, which).0,
            format!("{nested}ふ"),
            "{which:?}: Tab during a composition"
        );
        pair.reset(&mut shell, which, "Birch", at(5), false);
        shell.press("tab");
        assert!(
            !has_keyboard(&mut shell),
            "{which:?}: Tab outside a list moves the keyboard on"
        );
        // Both editors apply the whole Markdown edit in one step, even when Enter must
        // separate the list from the paragraph above it.
        for (before, after) in [
            ("Pond\n- ‸fish", "Pond\n\n- \n- ‸fish"),
            ("- First\n\n  second‸", "- First\n\n  second\n- ‸"),
            ("- > ‸", "- ‸"),
            ("> a‸\n> b", "> a\n> ‸\n> b"),
        ] {
            let state = |s: &str| (s.replace('‸', ""), at(s.find('‸').unwrap()), false);
            let original = state(before);
            pair.reset(&mut shell, which, &original.0, original.1.clone(), false);
            shell.press("enter");
            assert_eq!(
                pair.state(&mut shell, which),
                state(after),
                "{which:?}: Enter on {before:?}"
            );
            shell.press("ctrl-z");
            assert_eq!(
                pair.state(&mut shell, which),
                original,
                "{which:?}: Undo on {after:?}"
            );
        }
        // Enter in an unclosed fence is a plain break. Ctrl+B across two items does nothing.
        for (before, selected, key, after) in [
            ("- ash\n\t+ birch", "", "enter", "- ash\n\t+ birch\n\t+ "),
            ("- ```", "", "enter", "- ```\n"),
            (
                "- ash\n\t+ birch",
                "ash\n\t+ birch",
                "ctrl-b",
                "- ash\n\t+ birch",
            ),
            // Marks that would change a link's target or end a heading do nothing; marks
            // inside a link's words keep its target.
            (
                "[[Fireball|Blast]]",
                "Blast",
                "ctrl-b",
                "[[Fireball|**Blast**]]",
            ),
            ("[[Fireball]]", "Fireball", "ctrl-b", "[[Fireball]]"),
            (
                "[the ford](ferry.md)",
                "ford](ferry",
                "ctrl-i",
                "[the ford](ferry.md)",
            ),
            ("Gate\n---", "Gate\n---", "ctrl-b", "Gate\n---"),
            // Enter in an item does not turn the paragraph below it into code.
            (
                "- Watch\n\n    Bring a **torch**.",
                "\n\n    Bring",
                "enter",
                "- Watch\n\n\n    Bring a **torch**.",
            ),
        ] {
            let from = if selected.is_empty() {
                before.len()
            } else {
                before.find(selected).unwrap()
            };
            let selection = if key == "enter" {
                from..from
            } else {
                from..from + selected.len()
            };
            pair.reset(&mut shell, which, before, selection, false);
            shell.press(key);
            assert_eq!(
                pair.state(&mut shell, which).0,
                after,
                "{which:?}: {key} on {before:?}"
            );
        }
    }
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
    let mut shell = Shell::new("gpui-note-editor-compose", Seed::Empty);
    let pair = show(&mut shell, NOTE);
    let start = NOTE.find("Pay").unwrap() - 6;
    let end = NOTE.find("ferryman").unwrap() + "ferryman".len();
    let compose = |shell: &mut Shell, at: usize| {
        // A composition the step before left open ends empty first, as Esc ends it: a write
        // during a composition keeps its letters (issue 988), and this reset is not the DM's.
        shell.update(|_, window, cx| {
            let input = pair.note.input(cx);
            if input.update(cx, |input, cx| {
                input.marked_text_range(window, cx).is_some()
            }) {
                pair.note.commit("", window, cx);
            }
        });
        pair.reset_note_at(shell, NOTE, at);
        shell.update(|_, window, cx| pair.note.compose("か", window, cx));
    };
    let marked = |shell: &mut Shell| {
        shell.update(|_, window, cx| {
            let input = pair.note.input(cx);
            input.update(cx, |input, cx| {
                input.marked_text_range(window, cx).is_some()
            })
        })
    };
    let ended = |at: usize| format!("{}か{}", &NOTE[..at], &NOTE[at..]);
    // Nothing re-seats while text is marked.
    compose(&mut shell, start);
    let before = SET_VALUES.get();
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(SET_VALUES.get(), before, "no re-seat while text is marked");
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
    // A view change commits the marked letters once. Both views must
    // keep the caret immediately after those bytes in the same list item.
    compose(&mut shell, end);
    let after = end + "か".len();
    for source in [true, false] {
        shell.press("ctrl-e");
        assert_eq!(shell.inspect(|cx| pair.note.is_source(cx)), source);
        assert!(!marked(&mut shell));
        assert_eq!(
            pair.state(&mut shell, Which::Note),
            (ended(end), after..after, false)
        );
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
    // A task box press: the composition ends where it is, which makes the words another
    // document than the one the box was pressed in, so that release does nothing (a held control
    // acts only in the document it was pressed in); the next press changes the box.
    compose(&mut shell, end);
    shell.click("Done task: Feed the horses");
    assert_eq!(
        pair.note_text(&mut shell),
        ended(end),
        "a task box: the composition ended, and the box stayed"
    );
    shell.click("Done task: Feed the horses");
    assert_eq!(
        pair.note_text(&mut shell),
        ended(end).replacen("- [x] Feed", "- [ ] Feed", 1),
        "a task box: the next press changed it"
    );
    // A composition, then a press below the last block: the letters stay where they were
    // composed, and the caret goes to the note's end as it is after them (the press brings no
    // byte, the move works it out).
    let words = "Birch\n\nAlder";
    pair.reset_note_at(&mut shell, words, 2);
    shell.update(|_, window, cx| pair.note.compose("か", window, cx));
    let last = drawn(&mut shell, "Alder");
    shell.click_at(gpui::point(last.left() + px(8.0), last.bottom() + px(36.0)));
    shell.type_text("X");
    assert_eq!(
        *pair.note_words.borrow(),
        "Biかrch\n\nAlderX",
        "the press below after a composition"
    );
    // A composition, then Home: Home is one of the note's keys, so the letters land first.
    pair.reset_note_at(&mut shell, words, 2);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    shell.press("home");
    assert_eq!(
        *pair.note_words.borrow(),
        "Biかrch\n\nAlder",
        "the marked letters were delivered before Home moved away"
    );
    assert_eq!(pair.note_selection(&mut shell), 0..0);
    // T2: a press inside the open block is the DM's move: the marked letters land first.
    {
        let words = "Birch grove";
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, 6);
        shell.update(|_, window, cx| pair.note.compose("か", window, cx));
        let at = shell.inspect(|cx| pair.note.bounds_at(0, cx)).unwrap();
        shell.click_at(at.center());
        shell.type_text("X");
        assert_eq!(*pair.note_words.borrow(), "XBirch かgrove");
    }
    // T5: PageUp during a composition ends it in place (the explicit end of `dm`).
    {
        let words = "Birch grove";
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, 2);
        shell.update(|_, window, cx| pair.note.compose("か", window, cx));
        shell.press("pageup");
        shell.type_text("x");
        assert_eq!(*pair.note_words.borrow(), "Biかxrch grove");
    }
    // Ctrl+V during a composition: the note ends it in its key (its report comes later, and is
    // that end), then the text area pastes. Each report is taken with its own words, so the
    // end is taken once and the paste lands after the composed letter.
    {
        let pair = show(&mut shell, "ab");
        pair.reset_note_at(&mut shell, "ab", 1);
        shell.update(|_, window, cx| {
            pair.note.compose("か", window, cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("X".to_owned()));
        });
        shell.press("ctrl-v");
        assert_eq!(
            *pair.note_words.borrow(),
            "aかXb",
            "a paste during a composition: the composed letter, then the pasted one"
        );
        pair.consistent(&mut shell, "a paste during a composition");
    }
    // T2: Tab during a composition: the blur is the DM's move, so the marked letters stay in the words.
    {
        let pair = show(&mut shell, "Moss");
        let mut results = vec![];
        for commit in [true, false] {
            pair.reset_note_at(&mut shell, "Moss", 2);
            shell.update(|_, window, cx| {
                pair.note.compose("か", window, cx);
                if commit {
                    pair.note.commit("か", window, cx);
                }
            });
            shell.press("tab");
            shell.type_text("x");
            results.push(pair.state(&mut shell, Which::Note));
        }
        assert_eq!(
            results[1], results[0],
            "Tab commits the marked text before acting"
        );
    }
    // Ctrl+B and Ctrl+I during a composition do nothing: the text stays marked, and the commit
    // lands where it was composed, in the note and in a plain source field alike.
    {
        let pair = show(&mut shell, "- fir");
        for which in [Which::Note, Which::Plain] {
            for key in ["ctrl-b", "ctrl-i"] {
                pair.reset(&mut shell, which, "- fir", 5..5, false);
                let (note, plain) = (pair.note.clone(), pair.plain.clone());
                let input = shell.update(move |_, window, cx| match which {
                    Which::Note => {
                        note.compose("ふ", window, cx);
                        note.input(cx)
                    }
                    Which::Plain => {
                        plain.compose("ふ", window, cx);
                        plain.input()
                    }
                });
                shell.press(key);
                let held = shell.update(|_, window, cx| {
                    input.update(cx, |input, cx| {
                        input.marked_text_range(window, cx).is_some()
                    })
                });
                assert!(held, "{which:?} {key}: the text stays marked");
                let (note, plain) = (pair.note.clone(), pair.plain.clone());
                shell.update(move |_, window, cx| match which {
                    Which::Note => note.commit("舟", window, cx),
                    Which::Plain => plain.commit("舟", window, cx),
                });
                assert_eq!(
                    pair.state(&mut shell, which).0,
                    "- fir舟",
                    "{which:?} {key}: the commit lands where it was composed"
                );
            }
        }
    }
    // Issue 982: the whole of a long note selected, so the open block is every row: a
    // composition in place of the selection, its commit, its Undo, then new lines at the end.
    let words = "Road to the ford.\n\n".repeat(300);
    let pair = show(&mut shell, &words);
    pair.reset_note_at(&mut shell, &words, 0);
    shell.press("ctrl-a");
    assert_eq!(pair.note_selection(&mut shell), 0..words.len());
    shell.update(|_, window, cx| {
        assert!(
            pair.note
                .input(cx)
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        pair.note.compose("ふ", window, cx);
    });
    shell.update(|_, window, cx| pair.note.commit("舟", window, cx));
    assert_eq!(
        pair.note_text(&mut shell),
        "舟",
        "the commit takes the selection's place"
    );
    shell.press("ctrl-z");
    assert_eq!(
        pair.note_text(&mut shell),
        words,
        "Undo gives the note back"
    );
    shell.press("ctrl-end enter enter enter");
    shell.type_text("End");
    assert!(
        pair.note_text(&mut shell).ends_with("\n\n\nEnd"),
        "new lines land at the note's end"
    );
}

/// K7: `set_caret` far below opens that block and brings it into view; Down past the view's
/// bottom keeps the caret in view; a wheel scroll away stays until the selection changes.
#[test]
fn the_caret_comes_into_view() {
    let mut shell = Shell::new("gpui-note-editor-view", Seed::Empty);
    // Issue 982: long enough that the row of line 50 is not placed before the caret goes there.
    let long: String = (0..400)
        .map(|n| format!("Line {n} of the long note.\n\n"))
        .collect();
    let pair = show(&mut shell, &long);
    let frame = shell.expect_bounds("Note editor", "the note's frame");
    let in_view = |shell: &mut Shell| {
        let caret = shell
            .inspect(|cx| pair.note.caret_bounds(cx))
            .expect("the caret is drawn");
        caret.top() >= frame.top() && caret.bottom() <= frame.bottom()
    };
    let far = long.find("Line 350").unwrap();
    let placed = crate::gui::kit::markdown::LAST_PLACED.with(|last| {
        last.borrow().as_ref().is_some_and(|placed| {
            placed
                .rows
                .iter()
                .any(|(_, source, _)| *source == Some(far))
        })
    });
    assert!(
        !placed,
        "the far line's row is not placed before the caret goes there"
    );
    pair.reset_note_at(&mut shell, &long, far);
    assert!(
        in_view(&mut shell),
        "set_caret far below brought the caret into view"
    );
    let open = pair.open_text(&mut shell);
    assert_eq!(open, "Line 350 of the long note.");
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
    let height = NOTE_HEIGHT.replace(280.);
    shell.update(|_, _, cx| cx.notify());
    assert!(
        !in_view(&mut shell),
        "shrinking keeps a deliberate scroll away"
    );
    NOTE_HEIGHT.set(height);
    shell.update(|_, _, cx| cx.notify());
    shell.press("right");
    assert!(in_view(&mut shell), "a caret move brings it back");
    // PageUp and PageDown scroll the column by its height less a line; the caret stays.
    let caret = pair.note_selection(&mut shell);
    let column = |shell: &mut Shell| {
        shell.inspect(|cx| {
            let scroll = &pair.note.scroll(cx);
            (scroll.offset().y, scroll.bounds().size.height)
        })
    };
    let (before, height) = column(&mut shell);
    shell.press("pageup");
    let (up, _) = column(&mut shell);
    assert!(
        (f32::from(up - before) - f32::from(height - Type::Prose.line_px())).abs() <= 1.0,
        "PageUp scrolled a view less a line: {before:?} to {up:?}"
    );
    assert_eq!(
        pair.note_selection(&mut shell),
        caret,
        "PageUp moved no caret"
    );
    shell.press("pagedown");
    assert_eq!(column(&mut shell).0, before, "PageDown scrolled back");
    assert_eq!(
        pair.note_selection(&mut shell),
        caret,
        "PageDown moved no caret"
    );

    for source in [false, true] {
        pair.reset_note_at(&mut shell, "First", 5);
        if source {
            shell.press("ctrl-e");
        }
        let mut words = String::from("First");
        for n in 1..=50 {
            shell.press("enter");
            assert!(
                in_view(&mut shell),
                "Enter before line {n}, source {source}"
            );
            let line = format!("Bell {n}");
            shell.insert_text(&line);
            assert!(in_view(&mut shell), "Typing line {n}, source {source}");
            words.push('\n');
            words.push_str(&line);
        }
        let wrapped = " on the water".repeat(200);
        shell.insert_text(&wrapped);
        assert!(in_view(&mut shell), "Wrapped prose, source {source}");
        words.push_str(&wrapped);
        assert_eq!(pair.note_text(&mut shell), words);
        shell.scroll(
            middle,
            gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(600.0))),
            gpui::Modifiers::default(),
        );
        assert!(!in_view(&mut shell), "the wheel can still scroll away");
        shell.press("ctrl-end");
        assert!(in_view(&mut shell), "Ctrl+End at the end, source {source}");
    }
}

/// K8: a quiet frame splits nothing, prepares nothing and sets no words.
#[test]
fn a_quiet_frame_does_nothing() {
    let mut shell = Shell::new("gpui-note-editor-quiet", Seed::Empty);
    let pair = show(&mut shell, NOTE);
    let at = NOTE.find("Feed").unwrap();
    pair.reset_note_at(&mut shell, NOTE, at);
    let count = || {
        (
            splat_content_ui::note_editor::splits(),
            SET_VALUES.get(),
            crate::gui::kit::markdown::PREPARES.get(),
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
    // Not a quiet frame: the art index coming in prepares the words again and splits the note
    // once (the signature of a rare failure of the check above, when a load ends during it).
    let before = count();
    shell.update_and_notify(|root| {
        crate::art::use_index(&root.ctx, std::sync::Arc::default());
    });
    let after = count();
    assert_eq!(
        (after.0 - before.0, after.1 - before.1, after.2 - before.2),
        (1, 0, 1),
        "the art index: one prepare and one split"
    );
    // Heading folds cost a typed letter nothing that grows with the note while no fold exists:
    // no heading is read for them, and the Reader's one prepare is its parse (its fold controls
    // come from it). With a fold, a typed letter reads the headings once (the owner checks the
    // fold against them) and prepares as before; a quiet frame reads and prepares nothing.
    let read = splat_content_ui::note_draft::headings::headings_read;
    let prepares = || crate::gui::kit::markdown::PREPARES.with(Cell::get);
    let feed = NOTE.find("Feed").unwrap();
    pair.reset(&mut shell, Which::Note, NOTE, feed..feed, false);
    let before = (read(), prepares());
    shell.type_text("x");
    let unfolded = (read() - before.0, prepares() - before.1);
    assert_eq!(unfolded.0, 0, "no fold: a typed letter reads no heading");
    shell.press("ctrl-shift-[");
    let heading = NOTE.find("## Tonight").unwrap();
    let tonight = heading + "## Tonight".len();
    assert_eq!(
        pair.state(&mut shell, Which::Note).1,
        tonight..tonight,
        "Tonight is folded"
    );
    // Linux GPUI reports the shifted symbol without a Shift modifier.
    #[cfg(target_os = "linux")]
    {
        let owner = shell.inspect(|cx| pair.note.folds(cx));
        let folded = || owner.read(|folds| folds.is_folded(heading));
        shell.press("ctrl-}");
        assert!(!folded(), "Ctrl+}} opens Tonight");
        shell.press("ctrl-{");
        assert!(folded(), "Ctrl+{{ folds Tonight");
    }
    pair.note.set_caret_now(&mut shell, 0);
    let before = (read(), prepares());
    shell.type_text("y");
    assert_eq!(
        (read() - before.0, prepares() - before.1),
        (1, unfolded.1),
        "a fold: one read of the headings, and the prepares of a note with none"
    );
    let before = (read(), prepares());
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.notify());
    }
    assert_eq!((read(), prepares()), before, "a quiet frame with a fold");
    // The Reader keys its blocks on the note's string, not a hash of it: a change through each
    // door is drawn, each one at the same length.
    let drawn = |shell: &mut Shell, words: &str| shell.has_text(|text| text.contains(words));
    // The DM types a word in place of one, and the caret leaves the block.
    let dawn = NOTE.find("dawn").unwrap();
    pair.reset(&mut shell, Which::Note, NOTE, dawn..dawn + 4, false);
    shell.type_text("dusk");
    pair.note.set_caret_now(&mut shell, 0);
    assert!(drawn(&mut shell, "at dusk"), "the typed word is drawn");
    assert!(!drawn(&mut shell, "at dawn"));
    // The app writes the note.
    pair.own(&mut shell, &NOTE.replace("dawn", "dark"), 0);
    assert!(drawn(&mut shell, "at dark"), "the app's write is drawn");
    // A load.
    pair.other_words(&mut shell, NOTE);
    assert!(drawn(&mut shell, "at dawn"), "the loaded words are drawn");
    assert!(!drawn(&mut shell, "at dark"));
    // A seat change always writes the text area, even into equal words: two equal list items
    // share no text-area history.
    let twins = "- a\n- a\n";
    pair.reset_note_at(&mut shell, twins, 1);
    let before = SET_VALUES.get();
    shell.press("down");
    assert!(
        pair.note_selection(&mut shell).start >= 4,
        "Down went to the second item"
    );
    assert!(
        SET_VALUES.get() > before,
        "the second item's equal words were written again"
    );
    // S7: two equal styled items: a move from one to the other writes the second's words and
    // its styles with them (one function sets both).
    let words = "- **Moss**\n- **Moss**";
    pair.reset_note_at(&mut shell, words, 3);
    let styles =
        |shell: &mut Shell| shell.inspect(|cx| pair.note.input(cx).read(cx).decorations().to_vec());
    let first = styles(&mut shell);
    assert!(!first.is_empty(), "the first item's markup has styles");
    shell.press("down");
    assert!(pair.note_selection(&mut shell).end > words.find('\n').unwrap());
    assert_eq!(
        styles(&mut shell),
        first,
        "the second item has the same styles"
    );
    // T5: a move between equal styled items: the destination has its styles in the same update.
    {
        let words = "- **Ash**\n- **Ash**";
        let pair = show(&mut shell, words);
        pair.reset_note_at(&mut shell, words, 4);
        shell.update(|_, window, cx| {
            let input = pair.note.input(cx);
            let first = input.read(cx).decorations().to_vec();
            assert!(!first.is_empty());
            pair.note.set_caret(words.rfind("Ash").unwrap(), window, cx);
            assert_eq!(
                input.read(cx).decorations(),
                &first,
                "the destination has its source styles on the first frame"
            );
        });
    }
    // Issue 982: what a quiet frame and a typed key cost does not grow with the note. The cost
    // fixture at about 20 KB and 60 KB (a link and a task in every scene: rows with Tab stops),
    // each many times the view's height, with the caret in the middle scene's heading.
    let cost = |shell: &mut Shell, count: usize| {
        let note = scenes(count);
        let pair = show(shell, &note);
        let at = note.find(&format!("## Scene {}\n", count / 2)).unwrap() + 3;
        pair.reset_note_at(shell, &note, at);
        let counts = || {
            (
                crate::gui::kit::markdown::LAYOUTS.get(),
                crate::gui::kit::markdown::ROWS_MEASURED.get(),
            )
        };
        let (before, after) = shell.sample_frames(1, counts);
        let quiet = (after.0 - before.0, after.1 - before.1);
        let placed = crate::gui::kit::markdown::LAST_PLACED
            .with(|last| last.borrow().as_ref().map(|placed| placed.rows.len()))
            .expect("the note was placed");
        let before = counts();
        shell.type_text("x");
        let after = counts();
        let key = (after.0 - before.0, after.1 - before.1);
        (quiet, placed, key)
    };
    let (small, large) = (cost(&mut shell, 200), cost(&mut shell, 600));
    eprintln!(
        "issue 982 bound, (quiet (layouts, rows measured), placed rows, key (layouts, rows measured)): 20 KB {small:?}, 60 KB {large:?}"
    );
    assert_eq!(
        (small.0.1, large.0.1),
        (0, 0),
        "a quiet frame measures no row"
    );
    assert_eq!(
        small.0.0, large.0.0,
        "a quiet frame lays out as many words at 20 KB as at 60 KB"
    );
    assert!(
        small.0.0 < 60,
        "a quiet frame lays out the words of the rows near the view: {}",
        small.0.0
    );
    assert_eq!(
        small.1, large.1,
        "a quiet frame places as many rows at 20 KB as at 60 KB"
    );
    assert!(
        small.2.1 <= 2 && large.2.1 <= 2,
        "a typed key leaves the rows below it known: {} and {} rows measured",
        small.2.1,
        large.2.1
    );
    assert_eq!(
        small.2.0, large.2.0,
        "a typed key lays out as many words at 20 KB as at 60 KB"
    );
    assert!(
        small.2.0 < 400,
        "a typed key lays out the words of the rows near the view: {}",
        small.2.0
    );
}

/// Issue 982, the measure pass: the document is as tall as every drawn row laid out alone at its
/// width, after a load, a width change, an app's write in the middle and a typed key.
#[test]
fn the_rows_heights_are_their_laid_out_heights() {
    use crate::gui::kit::markdown::{CHECK_EVERY_ROW, LAST_PLACED};
    let mut shell = Shell::new("gpui-note-editor-heights", Seed::Campaign);
    let note = scenes(40);
    let pair = show(&mut shell, &note);
    CHECK_EVERY_ROW.set(true);
    let check = |shell: &mut Shell, what: &str| {
        shell.settle();
        let placed = LAST_PLACED
            .with(|last| last.borrow().clone())
            .expect("the note was placed");
        let fresh = placed.fresh.expect("every row laid out afresh");
        assert!(
            (placed.bounds.size.height - fresh).abs() < gpui::px(0.5),
            "{what}: the document is {:?} tall, its rows laid out alone {fresh:?}",
            placed.bounds.size.height
        );
    };
    pair.reset_note_at(&mut shell, &note, 0);
    check(&mut shell, "a load");
    pair.other_words(&mut shell, &scenes(43));
    check(&mut shell, "a load of other words");
    NOTE_WIDTH.with(|kept| kept.set(380.0));
    shell.update(|_, _, cx| cx.notify());
    check(&mut shell, "a width change");
    let middle = scenes(43).find("## Scene 21\n").unwrap();
    let written = format!(
        "{}A heron crossed the ford, and the long reeds bent under it.\n\n{}",
        &scenes(43)[..middle],
        &scenes(43)[middle..]
    );
    pair.own(&mut shell, &written, 0);
    check(&mut shell, "an app's write in the middle");
    shell.type_text("x");
    check(&mut shell, "a typed key");
    NOTE_WIDTH.with(|kept| kept.set(520.0));
    // The display's scale: text and borders snap to device pixels.
    for scale in [1.25_f32, 1.5, 2.0, 1.0] {
        shell.update(move |_, window, _| window.set_scale_factor(scale));
        check(&mut shell, &format!("a display scale of {scale}"));
    }
    // An edit to each kind of block between two long runs of words: only the rows equal to the
    // old ones from either end keep their heights.
    let chunk = "A line on the trail.\n\n".repeat(60);
    let mut words = format!(
        "{chunk}## Arrival\n\n1. **First**\n2. [The mill][mill]\n\n> Words by the ford.\n\n| Path | Water |\n| --- | --- |\n| Short | Deep |\n\n- [ ] Open\n\n{chunk}[mill]: https://example.com/mill\n"
    );
    pair.reset_note_at(&mut shell, &words, 0);
    check(&mut shell, "a load of every kind of block");
    for (old, new) in [
        ("1. **First**", "1. Inserted\n2. **First**"),
        (
            "[mill]: https://example.com/mill",
            "[elsewhere]: https://example.com/mill",
        ),
        ("> Words by", "Words by"),
        ("| --- | --- |", "no delimiter"),
        ("## Arrival", "### Arrival"),
        ("[ ] Open", "[x] Open"),
    ] {
        words = words.replace(old, new);
        pair.own(&mut shell, &words, 0);
        check(
            &mut shell,
            &format!("an app's write of {new:?} in place of {old:?}"),
        );
    }
    CHECK_EVERY_ROW.set(false);
    typing_while_a_far_image_loads();
}

/// Issue 982: scrolling moves no row. Down through a long note and back up in steps: each placed
/// row keeps its place in the document, the document keeps its height, and a row on screen is
/// drawn where its height places it.
#[test]
fn scrolling_moves_no_row() {
    use crate::gui::kit::markdown::LAST_PLACED;
    let mut shell = Shell::new("gpui-note-editor-scroll", Seed::Empty);
    let note = scenes(150);
    let pair = show(&mut shell, &note);
    pair.reset_note_at(&mut shell, &note, 0);
    let placed = |shell: &mut Shell| {
        shell.settle();
        LAST_PLACED
            .with(|last| last.borrow().clone())
            .expect("the note was placed")
    };
    let first = placed(&mut shell);
    let height = first.bounds.size.height;
    let scroll = shell.inspect(|cx| pair.note.scroll(cx));
    let mut seen: std::collections::HashMap<usize, gpui::Pixels> = Default::default();
    let mut placed_rows = std::collections::HashSet::new();
    let mut drawn = 0;
    for step in (0..40).chain((0..40).rev()) {
        scroll.set_offset(gpui::point(px(0.0), -px(173.0) * step as f32));
        let now = placed(&mut shell);
        assert_eq!(
            now.bounds.size.height, height,
            "step {step}: the document keeps its height"
        );
        for (row, _, top) in &now.rows {
            let at = *top - now.bounds.top();
            let kept = *seen.entry(*row).or_insert(at);
            assert_eq!(at, kept, "step {step}: row {row} keeps its place");
            placed_rows.insert(*row);
        }
        // The first row on screen is drawn at its top.
        let on_screen = now
            .rows
            .iter()
            .filter(|(_, _, top)| *top >= now.visible.start && *top < now.visible.end);
        for (row, source, top) in on_screen {
            let Some(source) = *source else { continue };
            let Some(spot) = shell.inspect(|cx| pair.note.drawn_point(source, cx)) else {
                continue;
            };
            assert!(
                (spot.y - *top).abs() < px(0.5),
                "step {step}: row {row} is drawn at {:?}, its height places it at {top:?}",
                spot.y
            );
            drawn += 1;
            break;
        }
    }
    assert!(drawn > 40, "rows on screen were checked: {drawn}");
    // The long note scrolled to its middle and to its end.
    let lowest = scroll.max_offset().y;
    scroll.set_offset(gpui::point(px(0.0), -lowest / 2.0));
    shell.settle();
    shell.capture("note-editor-long__01-scrolled-to-the-middle__1200x800");
    scroll.set_offset(gpui::point(px(0.0), -lowest));
    shell.settle();
    shell.capture("note-editor-long__02-scrolled-to-the-end__1200x800");
    assert!(
        placed_rows.len() > first.rows.len() * 2,
        "the walk placed rows the first frame did not: {} of {}",
        placed_rows.len(),
        first.rows.len()
    );
}

/// K9 and K10: the text area keeps the keyboard through a re-seat, and `bounds_at` gives the
/// caret's place after the crossing.
#[test]
fn the_keyboard_stays_through_a_crossing() {
    let mut shell = Shell::new("gpui-note-editor-focus", Seed::Empty);
    let pair = show(&mut shell, NOTE);
    let at = NOTE.find("Pay the ferryman").unwrap() + "Pay the ferryman".len();
    pair.reset_note_at(&mut shell, NOTE, at);
    shell.press("right");
    let next = NOTE.find("Feed").unwrap() - 6;
    let open = shell.inspect(|cx| {
        pair.note
            .model(cx, |model| model.seat().unwrap().start().get())
    });
    assert_eq!(open, next, "Right crossed into the next item");
    shell.press("end");
    shell.type_text("Q");
    let end = NOTE.find("the horses").unwrap() + "the horses".len();
    assert_eq!(
        pair.note_text(&mut shell),
        format!("{}Q{}", &NOTE[..end], &NOTE[end..]),
        "the keys pressed after the crossing acted in the next block"
    );
    let note = &pair.note;
    let (focused, caret, open_start) = shell.read_window(|window, cx| {
        (
            note.focused(window, cx),
            note.caret_bounds(cx),
            note.model(cx, |model| model.seat().unwrap().start().get()),
        )
    });
    assert!(focused, "the note kept the keyboard");
    assert_eq!(
        open_start,
        NOTE.find("Feed").unwrap(),
        "the next block is open, at its words: the caret left the mark"
    );
    let caret_at = pair.note_selection(&mut shell).end;
    let caret = caret.expect("K10: bounds_at gives the caret's place");
    let frame = shell.expect_bounds("Note editor", "the frame");
    assert!(
        frame.contains(&caret.origin),
        "the caret's place is in the note: {caret:?}"
    );
    let first = {
        shell
            .inspect(|cx| pair.note.bounds_at(caret_at - 1, cx))
            .expect("the letter before")
    };
    assert_eq!(first.top(), caret.top(), "on the caret's line");
    // R1: the keyboard goes elsewhere right after Down at an edge, then back: what is typed is
    // the note's (no key waits on a frame).
    let items = "- Raven\n- Larks";
    pair.reset_note_at(&mut shell, items, 3);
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
    shell.update(|_, window, cx| pair.note.focus(window, cx));
    shell.type_text("Q");
    assert!(
        pair.note_words.borrow().contains('Q'),
        "what is typed after coming back is saved: {:?}",
        pair.note_words.borrow()
    );
}

/// K11: a heading's own type, a table in Mono and code in Mono on the prose lines.
#[test]
fn a_heading_seat_takes_the_heading_type() {
    let mut shell = Shell::new("gpui-note-editor-type", Seed::Empty);
    let pair = show(&mut shell, NOTE);
    let section = "## Camp\nAt dusk.";
    pair.reset_note_at(&mut shell, section, 0);
    let left = shell.inspect(|cx| pair.note.bounds_at(0, cx).unwrap().left());
    pair.reset(&mut shell, Which::Note, section, 0..section.len(), false);
    assert_eq!(
        shell.inspect(|cx| pair.note.bounds_at(0, cx).unwrap().left()),
        left,
        "selecting across rows keeps the heading in place"
    );
    for (words, ty) in [
        ("The Ashford", Type::Title),
        ("Tonight", Type::Section),
        ("| Wolf", Type::Mono),
        ("The party", Type::Prose),
    ] {
        let at = NOTE.find(words).unwrap() + 2;
        pair.reset_note_at(&mut shell, NOTE, at);
        let height = shell.inspect(|cx| pair.note.caret_bounds(cx).map(|caret| caret.size.height));
        assert_eq!(
            height,
            Some(ty.line_px()),
            "{words}: the seat's type is {ty:?}"
        );
    }
    // The code block keeps the written Reader's line height while its letters are monospaced.
    let code = NOTE.find("let toll").unwrap();
    pair.reset(&mut shell, Which::Note, NOTE, code..code, false);
    let note = pair.note.clone();
    shell.inspect(|cx| {
        let at = |offset: usize| note.bounds_at(code + offset, cx).unwrap();
        assert_eq!(at(0).size.height, Type::Prose.line_px());
        let narrow = at(1).left() - at(0).left();
        let wide = at(6).left() - at(5).left();
        assert!(
            narrow > px(0.0) && (narrow - wide).abs() < px(0.1),
            "an open code block gives l and o the same width: {narrow:?}, {wide:?}"
        );
    });
    // Open inline code in a paragraph and keep typing. Only the code changes face.
    pair.reset_note_at(&mut shell, "ilW `iW`", 6);
    shell.type_text("l");
    assert_eq!(&*pair.note_words.borrow(), "ilW `ilW`");
    shell.inspect(|cx| {
        let x = |i| pair.note.bounds_at(i, cx).unwrap().left();
        let width = |i| x(i + 1) - x(i);
        assert!(width(2) > width(0), "the prose keeps its proportional face");
        assert!(
            width(5) > px(0.) && (width(5) - width(7)).abs() < px(0.1),
            "inline i and W have equal advances: {:?}, {:?}",
            width(5),
            width(7)
        );
    });
    // Opening a nested item's words or its marker must not turn its indent into code.
    for words in [
        "- Parent\n    - **iW** *words*",
        "- Parent\n\t- **iW** *words*",
    ] {
        let start = words.find("iW").unwrap();
        for caret in [start, words.rfind('-').unwrap()] {
            pair.reset_note_at(&mut shell, words, caret);
            shell.inspect(|cx| {
                let x = |i| pair.note.bounds_at(start + i, cx).unwrap().left();
                assert!(
                    x(2) - x(1) > x(1) - x(0),
                    "nested prose keeps its proportional face at {caret} in {words:?}"
                );
            });
        }
    }
    let nested = "- The first job\n    - **Target:** the old mill.\n    - **Plan:** *speak with dead* could be a compromise.\n- The party rested.";
    pair.reset_note_at(&mut shell, nested, nested.find("with").unwrap());
    shell.capture("note-editor__nested-item__1200x800");
    let long = format!("One `{}` end", "iiii ".repeat(36));
    pair.reset_note_at(&mut shell, &long, long.len());
    shell.inspect(|cx| {
        let input = pair.note.input(cx);
        let area = input.read(cx).input_bounds();
        for i in 0..long.len() {
            let glyph = pair.note.bounds_at(i, cx).unwrap();
            assert!(
                glyph.left() <= area.right() + px(1.) && glyph.bottom() <= area.bottom() + px(1.),
                "byte {i} of inline code at {glyph:?} outside {area:?}"
            );
        }
    });
    // The text area fits the rows its words wrap to in the seat's type: a long table row opened
    // from a paragraph (a narrower type) shows every row, with nothing to scroll, after only the
    // frames the editor asks for (the read delivers them: `update_unsettled`).
    let words = "Before the table.\n\n| Name | Race | Features |\n| --- | --- | --- |\n| \
        [[Advocate Halori]] | Tiefling | An old tiefling with many dull iron [[Horn Rings\\|horn \
        rings]], worn smooth. An official's sash and an old pistol, both plain. Soft-spoken, \
        unhurried, and kind in a way that makes people tell him more than they meant to. |\n";
    pair.reset(&mut shell, Which::Note, words, 2..2, false);
    let end = words.len() - 1;
    let note = pair.note.clone();
    shell.update_unsettled(move |_, window, cx| note.set_caret(end, window, cx));
    let note = pair.note.clone();
    let (area, last, offset, rows) = shell.update_unsettled(move |_, _, cx| {
        let input = note.input(cx);
        let input = input.read(cx);
        let text = input.value().to_string();
        let last = input.range_to_bounds(&(text.len()..text.len()));
        let rows = row_starts(input, &text).len();
        (input.input_bounds(), last, input.scroll_offset(), rows)
    });
    assert!(rows > 4, "the row wraps: {rows} rows");
    assert_eq!(offset.y, px(0.0), "the open table does not scroll");
    let last = last.expect("the end's caret place");
    assert!(
        last.bottom() <= area.bottom() + px(0.5),
        "the open table's last row ({last:?}) is inside its text area ({area:?})"
    );
    // R9: the styles follow the words the text area holds, whoever changed them: `## ` typed
    // before a paragraph's words gives it a section rule; `**x**` typed is styled at once.
    pair.reset_note_at(&mut shell, "Raven", 0);
    shell.type_text("## ");
    assert_eq!(*pair.note_words.borrow(), "## Raven");
    assert_eq!(
        shell.inspect(|cx| pair.note.rules(cx)),
        vec!["Raven".len()],
        "the rule follows the visible heading"
    );
    shell.press("ctrl-e");
    let rules = shell.inspect(|cx| pair.note.rules(cx));
    assert_eq!(
        rules,
        vec!["## Raven".len()],
        "the typed heading has its rule"
    );
    shell.press("ctrl-e");
    shell.press("end");
    shell.type_text(" **x**");
    let (styled, shown) = shell.inspect(|cx| {
        (
            pair.note.styled(cx),
            pair.note.input(cx).read(cx).value().to_string(),
        )
    });
    assert_eq!(styled, shown, "the styles are made from the words shown");
    assert_eq!(shown, "Raven x");
    assert_eq!(*pair.note_words.borrow(), "## Raven **x**");
    shell.press("ctrl-home");
    shell.type_text("Old ");
    assert_eq!(
        *pair.note_words.borrow(),
        "## Old Raven **x**",
        "typing at the first visible letter keeps the heading"
    );
    let pair = show(&mut shell, NOTE);
    // F2: opening a section heading leaves the same clear page below its words.
    let heading = NOTE.find("## Tonight").unwrap();
    let below = NOTE.find("The party").unwrap();
    let frame = shell.expect_bounds("Note editor", "the frame");
    let image = shell.screenshot();
    let x = f32::from(frame.left() + px(300.0)) as u32;
    let y = f32::from(frame.top()) as u32;
    // The surrounding page continues to the right of the fixed-width editor.
    let page = *image.get_pixel(f32::from(frame.right() + px(8.0)) as u32, y + 4);
    let inside = *image.get_pixel(x, y + 4);
    let edge_at_rest = *image.get_pixel(x, y);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| {
        note.set_caret(below, window, cx);
        note.focus(window, cx);
    });
    // The heading's line, drawn (opening it moves no line: K12).
    let top = drawn(&mut shell, "Tonight").top();
    let rule_row = |shell: &mut Shell, at: usize| -> Option<u32> {
        shell.update(|_, window, cx| pair.note.set_caret(at, window, cx));
        assert_eq!(shell.expect_bounds("Note editor", "focused"), frame);
        let image = shell.screenshot();
        assert_ne!(*image.get_pixel(x, y), page, "focus marks the note");
        // Sample beyond the heading's words, where only a rule could appear.
        let line = f32::from(Type::Section.line_px());
        (f32::from(top) as u32 + 4..(f32::from(top) + line) as u32 + 12)
            .find(|y| *image.get_pixel(x, *y) != inside)
    };
    let closed = rule_row(&mut shell, below);
    let open = rule_row(&mut shell, heading + 4);
    assert_eq!(
        (inside, edge_at_rest, closed, open),
        (page, page, None, None),
        "the resting note and both heading states leave the page clear"
    );
}

/// K12: opening a block moves nothing else. For every paragraph, heading, list item and blank
/// run, the window y of each later block's words is the same with that block open as at rest,
/// in the fixture and in the quote note (a blank `>` line is a blank run). A list item opens
/// at its line's start (its mark shows as source) and at its words (its mark stays drawn).
/// Exempt: a table, a code block, a figure, an embed, a comment, a rule (their source lines
/// and drawn height differ).
#[test]
fn opening_a_block_moves_nothing_else() {
    let mut shell = editor_shell("gpui-note-editor-parity");
    let mut moved = Vec::new();
    // Each note's marks: each block's words, found by their first words in what the Reader
    // drew. Every tested block has one after it; blocks from the last mark on are not tested.
    const NOTE_MARKS: &[&str] = &[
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
    // Issue 982: the fixture again below 200 lines, opened from the note's top, so each block
    // opens in a row that is not placed when it opens.
    let filler: String = (0..200).map(|n| format!("Filler line {n}.\n\n")).collect();
    let long = format!("{filler}{NOTE}");
    let notes: [(&str, &[&str], usize); 3] = [
        (NOTE, NOTE_MARKS, 0),
        (
            QUOTE_NOTE,
            &[
                "Before the quote",
                "The ferry waits",
                "Rope",
                "Tar",
                "Oars",
                "After the list",
                "Tolls",
                "After the callout",
            ],
            0,
        ),
        (&long, NOTE_MARKS, filler.len()),
    ];
    for (words, marks, from) in notes {
        let last = marks[marks.len() - 1];
        // At the usual width and at a narrow one, where every wrap of the open block must agree.
        for width in [520.0, 300.0] {
            NOTE_WIDTH.with(|kept| kept.set(width));
            let pair = show_note(&mut shell, words);
            let frame = shell.expect_bounds("Note editor", "the frame");
            // Where each mark is in the document: its window y less the column's scroll, so a scroll
            // between two measures changes nothing.
            let place = |shell: &mut Shell| -> Vec<(usize, Option<f32>)> {
                let scrolled = shell.inspect(|cx| f32::from(pair.note.scroll(cx).offset().y));
                let texts = shell.texts();
                marks
                    .iter()
                    .map(|mark| {
                        let at = words.find(mark).unwrap();
                        let y = texts
                            .iter()
                            .find(|(text, bounds)| {
                                text.contains(mark)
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
                .map(|mark| (words.find(mark).unwrap(), None))
                .collect();
            let steps = if from > 0 { 60 } else { 12 };
            for step in 0..steps {
                shell.update(|_, _, cx| {
                    let scroll = pair.note.scroll(cx);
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
            for segment in segments(words) {
                if !matches!(
                    segment.kind,
                    BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::Item | BlockKind::Blank
                ) || words[segment.text.clone()].starts_with("![[")
                    || segment.text.start >= words.find(last).unwrap()
                    || segment.text.start < from
                    // Exempt (ruled): a block whose shown inline markup can wrap a line differently.
                    || (words[segment.text.clone()].contains(['*', '`', '[', '_', '~'])
                        && !words[segment.text.clone()].trim_start().starts_with("- ["))
                {
                    continue;
                }
                // An item opens with its mark as source, and at its words with its mark drawn.
                let opens = std::iter::once(segment.text.start)
                    .chain(segment.mark.as_ref().map(|mark| mark.end));
                for at in opens {
                    if from > 0 {
                        // From the note's top: the block is not placed when it opens.
                        shell.update(|_, _, cx| {
                            pair.note
                                .scroll(cx)
                                .set_offset(gpui::point(px(0.0), px(0.0)));
                            cx.refresh_windows();
                        });
                        // Not in the band built for the view (a row with a Tab stop the keyboard
                        // can reach is built where it lies).
                        let near = crate::gui::kit::markdown::LAST_PLACED.with(|last| {
                            last.borrow().as_ref().is_some_and(|placed| {
                                let view = placed.visible.end - placed.visible.start;
                                placed.rows.iter().any(|(_, source, top)| {
                                    *source == Some(at) && *top < placed.visible.end + view
                                })
                            })
                        });
                        assert!(!near, "the block at {at} is near the view before it opens");
                    }
                    pair.reset_note_at(&mut shell, words, at);
                    // The next block's mark in the middle of the frame (where it was at rest, if nothing
                    // moved), so it can be measured.
                    if let Some((_, Some(y))) =
                        rest.iter().find(|(mark_at, _)| *mark_at > segment.text.end)
                    {
                        let (note, middle) =
                            (pair.note.clone(), *y - f32::from(frame.size.height) / 2.0);
                        shell.update(move |_, _, cx| {
                            let scroll = note.scroll(cx);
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
                            &words[segment.text.clone()]
                        ));
                            }
                        }
                        _ => moved.push(format!(
                            "at {width} px, with {:?} open, the next block was not measured",
                            &words[segment.text.clone()]
                        )),
                    }
                }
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
    // every width of the sweep (a short note holds it, so it is in view at every width). So
    // does a nested list item opened at its words, whose words also start where they are drawn:
    // its mark stays drawn in its column.
    let start = NOTE.find("A long paragraph").expect("the paragraph");
    let end = NOTE.find("Short line.").expect("its second line") + "Short line.".len();
    let item = "An item that keeps going so that it wraps over several rows: the ferry, the \
                mill, the old watchtower, the three standing stones and the inn by the ford.";
    let words = format!(
        "# Wrap\n\n{}\n\n- Ford\n  - [ ] {item}\n\nAfter.\n",
        &NOTE[start..end]
    );
    let segment = "# Wrap\n\n".len()..words.find("\n\n- Ford").expect("the end");
    let item_at = words.find(item).expect("the item");
    let pair = show_note(&mut shell, &words);
    let mut differ = Vec::new();
    for width in sweep_widths() {
        NOTE_WIDTH.with(|kept| kept.set(width));
        shell.update(|_, _, cx| cx.notify());
        if let Err(error) = wrap_breaks(&mut shell, &pair.note, &words, segment.clone(), "A long") {
            differ.push(format!("at {width} px: {error}"));
        }
        let item_words = item_at..item_at + item.len();
        if let Err(error) = wrap_breaks(&mut shell, &pair.note, &words, item_words, "An item") {
            differ.push(format!("at {width} px, the item: {error}"));
        }
        // wrap_breaks left the item open at its words: its first letter where it was drawn.
        let open = shell.inspect(|cx| pair.note.bounds_at(item_at, cx));
        shell.update(|_, window, cx| pair.note.set_caret(0, window, cx));
        let drawn = shell.text_bounds(|text| text.starts_with("An item"));
        match (open, drawn) {
            (Some(open), Some(drawn))
                if (open.left() - drawn.left()).abs() <= px(1.0)
                    && (open.top() - drawn.top()).abs() <= px(1.0) => {}
            (open, drawn) => differ.push(format!(
                "at {width} px, the open item's words start at {open:?}, drawn at {drawn:?}"
            )),
        }
    }
    // The Reader draws an item in a quote in the italic face. Its widths differ from the
    // upright face, even when the space for the words stays the same.
    let words = format!("Before.\n\n> - {item}\n\nAfter.\n");
    let start = words.find(item).expect("the quoted item");
    let pair = show_note(&mut shell, &words);
    for width in sweep_widths() {
        NOTE_WIDTH.with(|kept| kept.set(width));
        shell.update(|_, _, cx| cx.notify());
        let item_words = start..start + item.len();
        if let Err(error) = wrap_breaks(&mut shell, &pair.note, &words, item_words, "An item") {
            differ.push(format!("at {width} px, the quoted item: {error}"));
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
    let mut shell = Shell::new("gpui-note-editor-truth", Seed::Empty);
    // The fixture's forms, a quote note's, the quote cases, and a note with managed blocks: one
    // segment and one drawn block each.
    let with_managed = format!(
        "{NOTE}\n> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14\n\n<!-- splat:rolls d20 -->\nlast\n"
    );
    let cases = forms()
        .into_iter()
        .chain(forms_of(QUOTE_NOTE))
        .chain(QUOTE_CASES.map(str::to_owned))
        .map(|form| (form, None))
        .chain([(
            with_managed,
            Some(managed as splat_content_ui::note_editor::Managed),
        )]);
    for (form, managed) in cases {
        let form2 = form.clone();
        let (starts, rows) =
            shell.update(move |_, _, _| crate::gui::kit::markdown::written_starts(&form2, managed));
        let segments = segments_with(&form, managed);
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
        // The Reader draws by rows: one segment is one row (a segment whose line opens a quote
        // is a row on each side of the quote's mark, both at its start).
        let mut row_starts = rows.clone();
        row_starts.dedup();
        assert_eq!(
            row_starts,
            segments
                .iter()
                .map(|segment| segment.text.start)
                .collect::<Vec<_>>(),
            "the Reader's rows are the segments of {form:?}: {rows:?}"
        );
    }
}

/// An invented long note of `count` scenes (about 100 bytes each), three rows each: a heading,
/// a paragraph with links, a task.
fn scenes(count: usize) -> String {
    (0..count)
        .map(|n| {
            format!(
                "## Scene {n}\n\nThe party met **Mara {n}** at the [[Old Mill]] and spoke of the *river*.\n- [ ] Ask about toll {n}\n"
            )
        })
        .collect()
}

/// Issue 982, Tab from the open block: in a long note, Tab goes to the drawn link below the open
/// block and Shift+Tab to the one above, both far outside the rows built for the view (the rows
/// placed for the keyboard are drawn in row order, so GPUI's Tab order is the note's).
#[test]
fn tab_from_the_open_block_reaches_the_links_beside_it() {
    use crate::gui::kit::markdown::{FOCUSED, LAST_PLACED};
    let mut shell = Shell::new("gpui-note-editor-far-tab", Seed::Empty);
    let note: String = (0..600)
        .map(|n| {
            if n % 180 == 20 {
                format!("[Ford {n}](https://example.com/{n}) on a line.\n\n")
            } else {
                format!("Words on line {n}.\n\n")
            }
        })
        .collect();
    let pair = show(&mut shell, &note);
    let at = note.find("Words on line 290.").unwrap();
    let focused = || crate::gui::kit::probe::unique_name(|name| name.starts_with(FOCUSED));
    for (key, link) in [("tab", "Ford 380"), ("shift-tab", "Ford 200")] {
        pair.reset_note_at(&mut shell, &note, at);
        let (visible, view) = LAST_PLACED
            .with(|last| {
                last.borrow().as_ref().map(|placed| {
                    (
                        placed.visible.clone(),
                        placed.visible.end - placed.visible.start,
                    )
                })
            })
            .expect("the note was placed");
        let place = shell.expect_bounds(link, "the link beside the open block is drawn");
        assert!(
            place.top() > visible.end + view * 2.0 || place.bottom() < visible.start - view * 2.0,
            "{link} lies far outside the rows built for the view: {place:?}, view {visible:?}"
        );
        shell.press(key);
        assert_eq!(
            focused(),
            Some(format!("{FOCUSED}{link}")),
            "{key} from the open block goes to the link beside it"
        );
    }
    // The stops either side of the folded words are neither the first nor last in
    // the note. Empty headings put them beyond each other's visible rows.
    let folded = format!(
        "Lead.\n\n[Before](https://example.com/b)\n\n## First\n\n[Inside](https://example.com/i)\n\n### Child\n\nWords.\n\n{}## Next\n\n[After](https://example.com/a)\n",
        "## Empty\n\n".repeat(100)
    );
    pair.reset_note_at(&mut shell, &folded, 0);
    for (keys, stop) in [
        ("tab tab", "Section: First"),
        ("enter tab", "Section: Next"),
        ("shift-tab", "Section: First"),
        ("space tab", "Inside"),
    ] {
        shell.press(keys);
        assert_eq!(focused(), Some(format!("{FOCUSED}{stop}")), "after {keys}");
    }

    let label = "Visit /loc\ntoday";
    pair.reset_note_at(&mut shell, &format!("Lead.\n\n[{label}](Gate)"), 0);
    shell.press("tab");
    assert_eq!(
        focused(),
        Some(format!("{FOCUSED}{label}")),
        "a link across a line break keeps both lines in one Tab stop"
    );
}

/// A key typed before a far figure's image arrives keeps the document as tall as its rows.
fn typing_while_a_far_image_loads() {
    let mut shell = Shell::new("gpui-note-editor-walk-long", Seed::Campaign);
    let folder = campaign_path(&mut shell);
    std::fs::create_dir_all(folder.join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(350, 240)
        .save(folder.join("Figures/f1.png"))
        .unwrap();
    std::fs::write(
        folder.join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/f1.png\":\"Figures/f1.png\"}}\n```\n",
    )
    .unwrap();
    let art = std::sync::Arc::new(splat::content::art::ArtIndex::load([folder.as_path()]));
    shell.update(move |root, _, _| crate::art::use_index(&root.ctx, art));
    let body = "Words of the road.\n\n".repeat(160);
    let pair = show(&mut shell, &body);
    pair.reset_note_at(&mut shell, &body, 0);
    let next = format!(
        "{}{}{}",
        &body[..body.len() / 2],
        change_figure(1),
        &body[body.len() / 2..]
    );
    let _ = pair.write(|draft| {
        let TestDraft { words, versions } = draft;
        versions.own(words, &next, Some((0..0, false)));
    });
    shell.draw_before_delivery(|_, cx| cx.notify());
    // Input arrives before the app drains the queued image completion.
    shell.update(|_, window, cx| pair.note.commit("Q", window, cx));
    assert_eq!(pair.note_text(&mut shell), format!("Q{next}"));
    crate::gui::kit::markdown::CHECK_EVERY_ROW.set(true);
    shell.settle();
    crate::gui::kit::markdown::CHECK_EVERY_ROW.set(false);
    let r = crate::gui::kit::markdown::LAST_PLACED.with(|r| r.borrow().clone().unwrap());
    assert_eq!(
        r.fresh,
        Some(r.bounds.size.height),
        "typing during a far image load preserves document height"
    );
}

/// The mixed note the selection tint checks draw: `NOTE` (a heading, words with hidden markup
/// and a link whose target is hidden, a list with marks, a quote, a table, a code block, a rule,
/// a comment, blank lines, a wrapped paragraph), then a figure (`controls_art`) and a line.
fn tint_note() -> String {
    format!("{NOTE}\n*Watchtower* ([image](https://a/watchtower.png))\n\nLast line.\n")
}

/// The source line of `words` that holds byte `at`: its start and its end (its line break, or
/// the end of the words).
fn line_around(words: &str, at: usize) -> Range<usize> {
    let start = words[..at].rfind('\n').map_or(0, |at| at + 1);
    let end = words[at..].find('\n').map_or(words.len(), |n| at + n);
    start..end
}

/// The oracle of `a_selection_is_tinted_on_the_drawn_rows`, worked out from the drawn rows and
/// the words' caret places alone (`NoteHandle::drawn_rows`, `NoteHandle::drawn_carets`: the
/// layout's own positions and the source on each side), not from the tint: each box `range`
/// gives (top, left, right, height) and whether a line break's cell ends it (its width is the
/// tint's own). Words: each drawn character whose source the range holds (a thing with no
/// source of its own, a link's icon, when it holds its anchor byte), a row's characters one box, with a cell when the break of the row's line is in the range. A row with no words
/// is told by its line: a blank line or a comment, a cell when its break is in the range; a list
/// item's mark, when the range holds the line's start; a table row, the rule, the figure, whole
/// when the range holds any of its bytes before its break.
#[allow(clippy::type_complexity)]
fn tint_oracle(
    words: &str,
    (rows, carets): (
        &[crate::gui::kit::markdown::DrawnRow],
        &[(
            gpui::Pixels,
            gpui::Pixels,
            Vec<(usize, usize, gpui::Pixels)>,
            bool,
        )],
    ),
    marks: &[(gpui::Bounds<gpui::Pixels>, usize)],
    range: &Range<usize>,
) -> Vec<(f32, f32, Option<f32>, f32, bool)> {
    let mut boxes = Vec::new();
    let holds = |at: usize| range.start <= at && at < range.end;
    let meets = |bytes: Range<usize>| bytes.start < range.end && range.start < bytes.end;
    for row in rows {
        let (top, height) = (f32::from(row.top), f32::from(row.bottom - row.top));
        let first = row.stops.iter().map(|stop| stop.0).min().expect("a stop");
        let line = line_around(words, first);
        let text = &words[line.clone()];
        let lone = row.stops.len() == 1;
        let x = f32::from(row.stops[0].1);
        let whole = |bytes: Range<usize>, boxes: &mut Vec<_>| {
            if meets(bytes) {
                boxes.push((top, x, None, height, false));
            }
        };
        match () {
            // A folded comment has one visible mark for its whole source.
            () if lone && text.starts_with("<!--") => whole(line.clone(), &mut boxes),
            () if lone && text.trim().is_empty() => {
                if line.end < words.len() && holds(line.end) {
                    boxes.push((top, x, Some(x), height, true));
                }
            }
            () if lone && text.starts_with('|') => {
                // The header row holds the delimiter line under it.
                let next = line_around(words, (line.end + 1).min(words.len()));
                let end = if words[next.clone()].starts_with("| ---") {
                    next.end
                } else {
                    line.end
                };
                whole(line.start..end, &mut boxes);
            }
            () if lone && (text == "---" || text.starts_with("*Watchtower*")) => {
                whole(line.clone(), &mut boxes);
            }
            // Words: from the caret places below.
            () => {}
        }
    }
    // A list item's mark (no stop of its own: its row's first stop is its words' start) is
    // tinted whole when the range holds its line's start.
    for (bounds, start) in marks {
        let text = &words[line_around(words, *start)];
        assert!(
            ["- [ ] ", "- [x] ", "  - "]
                .iter()
                .any(|lead| text.starts_with(lead)),
            "a mark is drawn at a list item's line start: {start}"
        );
        if holds(*start) {
            boxes.push((
                f32::from(bounds.top()),
                f32::from(bounds.left()),
                None,
                f32::from(bounds.size.height),
                false,
            ));
        }
    }
    // Words: each drawn character between two caret places is tinted when the range holds its
    // source (from the source after the place before it to the source before the place after
    // it; a thing with no source of its own, when the range holds its place); a row's tinted
    // characters make its box. A line's last row ends in a cell when its line break is in the
    // range.
    for (top, bottom, places, ends_line) in carets {
        let (top, height) = (f32::from(*top), f32::from(*bottom - *top));
        let mut span: Option<(f32, f32)> = None;
        for pair in places.windows(2) {
            let ((_, after, from), (before, _, to)) = (pair[0], pair[1]);
            if to - from > px(0.01)
                && range.start <= after
                && before <= range.end
                && (after < before || before < range.end)
            {
                let (from, to) = (f32::from(from), f32::from(to));
                span =
                    Some(span.map_or((from, to), |(left, right)| (left.min(from), right.max(to))));
            }
        }
        let Some(&(last, _, end)) = places.last() else {
            continue;
        };
        let end = f32::from(end);
        let cell = *ends_line && words[last..].find('\n').is_some_and(|at| holds(last + at));
        match (span, cell) {
            (Some((left, right)), true) if (right - end).abs() < 0.5 => {
                boxes.push((top, left, Some(right), height, true));
            }
            (Some((left, right)), true) => {
                boxes.push((top, left, Some(right), height, false));
                boxes.push((top, end, Some(end), height, true));
            }
            (Some((left, right)), false) => boxes.push((top, left, Some(right), height, false)),
            (None, true) => boxes.push((top, end, Some(end), height, true)),
            (None, false) => {}
        }
    }
    boxes
}

/// Issue 983, part 1: the Reader paints a source range on its drawn rows. For each kind of
/// block of a mixed note (and ranges whose ends lie in hidden markup), and for seeded random
/// ranges, the boxes the paint's function gives (`NoteHandle::tint`) are the oracle's, worked
/// out from the drawn rows' caret stops and the items' marks (`tint_oracle`), row by row: the
/// same tops, lefts, rights and heights; a line break's cell is one space wide, the same on
/// every prose row.
#[test]
fn a_selection_is_tinted_on_the_drawn_rows() {
    let mut shell = Shell::new("gpui-note-editor-tint", Seed::Empty);
    let _art = controls_art(&mut shell);
    let words = tint_note();
    let pair = show(&mut shell, &words);
    let note = pair.note.clone();
    let at = |what: &str| {
        words
            .find(what)
            .unwrap_or_else(|| panic!("{what:?} is in the note"))
    };
    // A range for each kind, then ranges whose ends lie inside hidden markup.
    let mut ranges = vec![
        at("## Tonight")..at("The party"),
        at("The party")..at("- [ ]"),
        at("- [ ]")..at("> The river"),
        at("> The river")..at("| Name"),
        at("| Name")..at("```"),
        at("```")..at("---"),
        at("---")..at("![["),
        at("![[")..at("## Later"),
        at("A long")..at("The end"),
        at("*Watchtower*")..words.len(),
        at("Brindle") - 1..at("Hollow**") + 7,
        at("](https://") + 3..at("[[Mara") + 3,
        at("- [x]") + 1..at("Oats") + 2,
        at("| HP") + 2..at("| 11"),
        0..words.len(),
    ];
    let mut rng = Seeded(0x05EE_D983 | 1);
    for _ in 0..240 {
        let start = (rng.next() % (words.len() as u64 + 1)) as usize;
        let end = start + (rng.next() % (words.len() - start + 1) as u64) as usize;
        ranges.push(start..end);
    }
    // The drawn rows and where each byte's caret is drawn: the layout stays while the ranges are
    // asked about.
    // The drawn rows and the words' caret places: the layout stays while the ranges are asked
    // about.
    let (rows, carets, marks) = {
        shell.inspect(|cx| {
            (
                note.drawn_rows(cx),
                note.drawn_carets(cx),
                note.drawn_marks(cx),
            )
        })
    };
    assert!(
        rows.len() > 30,
        "the whole note is drawn: {} rows",
        rows.len()
    );
    let mut cells = Vec::new();
    let mut kinds = [0usize; 3];
    for range in ranges {
        let tint = {
            let (note, words, range) = (note.clone(), words.clone(), range.clone());
            shell.update(move |_, window, cx| note.tint(&words, range, window, cx))
        };
        let want = tint_oracle(&words, (&rows, &carets), &marks, &range);
        let mut got: Vec<_> = tint.iter().collect();
        got.sort_by(|a, b| {
            f32::from(a.top())
                .total_cmp(&f32::from(b.top()))
                .then(f32::from(a.left()).total_cmp(&f32::from(b.left())))
        });
        assert_eq!(
            got.len(),
            want.len(),
            "{range:?}: as many boxes as the oracle's\n got {got:?}\nwant {want:?}"
        );
        let mut want = want;
        want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for (got, (top, left, right, height, cell)) in got.into_iter().zip(want) {
            let near = |a: f32, b: f32| (a - b).abs() < 0.5;
            let (g_top, g_left, g_right, g_height) = (
                f32::from(got.top()),
                f32::from(got.left()),
                f32::from(got.right()),
                f32::from(got.size.height),
            );
            assert!(
                near(g_top, top) && near(g_left, left) && near(g_height, height),
                "{range:?}: a box at ({g_left}, {g_top}) {g_height} high, the oracle's at \
                 ({left}, {top}) {height} high"
            );
            match (right, cell) {
                (Some(right), true) => cells.push((height, g_right - right)),
                (Some(right), false) => assert!(
                    near(g_right, right),
                    "{range:?}: the box at ({left}, {top}) ends at {g_right}, the oracle's at \
                     {right}"
                ),
                (None, _) => assert!(g_right > g_left, "{range:?}: a whole row has width"),
            }
            kinds[match (right, cell) {
                (_, true) => 0,
                (Some(_), false) => 1,
                (None, _) => 2,
            }] += 1;
        }
    }
    // A cell is one space of its line's own type (the prose's, a code block's): narrower than
    // half its row's height, and the prose's on most rows.
    assert!(
        cells
            .iter()
            .all(|(height, width)| *width > 2.0 && *width < height / 2.0),
        "every cell is a space wide: {cells:?}"
    );
    let mut widths = std::collections::HashMap::new();
    for (_, width) in &cells {
        *widths
            .entry((width * 100.0).round() as i64)
            .or_insert(0usize) += 1;
    }
    let prose = widths.values().copied().max().unwrap_or(0);
    assert!(
        prose * 2 > cells.len(),
        "most cells are one width, the prose's space: {widths:?}"
    );
    assert!(
        kinds.iter().all(|count| *count > 20),
        "the ranges tinted cells, words and whole rows: {kinds:?}"
    );
}

/// Issue 983, part 1: the tint's cost. A frame with no range paints no box; with the whole of a
/// long note selected, the paint draws the function's boxes, only on the rows built near the
/// view (`markdown::rows_built`), not on the rows of the whole note.
#[test]
fn a_selection_tints_only_the_rows_built() {
    let mut shell = Shell::new("gpui-note-editor-tint-cost", Seed::Empty);
    let words: String = (0..400)
        .map(|n| format!("Row {n} keeps the **road** in view.\n\n"))
        .collect();
    let pair = show(&mut shell, &words);
    let tinted = || crate::gui::kit::markdown::TINTED.with(|tinted| tinted.take());
    tinted();
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.notify());
        shell.settle();
    }
    assert!(tinted().is_empty(), "no range: no box is painted");
    super::SHOWN_SELECTION.with(|shown| *shown.borrow_mut() = Some(0..words.len()));
    let built = crate::gui::kit::markdown::rows_built(&mut shell);
    tinted();
    shell.update(|_, window, _| window.refresh());
    shell.settle();
    let painted = tinted();
    let (function, column) = shell.read_window(|window, cx| {
        (
            pair.note.tint(&words, 0..words.len(), window, cx),
            pair.note.scroll(cx).bounds(),
        )
    });
    super::SHOWN_SELECTION.with(|shown| *shown.borrow_mut() = None);
    assert!(!function.is_empty(), "the whole note selected tints rows");
    assert!(
        painted.ends_with(&function),
        "the paint draws the function's boxes: painted {} boxes, the function {}",
        painted.len(),
        function.len()
    );
    // The rows built: those that cross the column's view and one view height above and below.
    let view = column.size.height;
    assert!(
        function.iter().all(|bounds| {
            bounds.bottom() >= column.top() - view - px(1.0)
                && bounds.top() <= column.bottom() + view + px(1.0)
        }),
        "every box is on a row built near the view {column:?}"
    );
    // Each row built gives its words' box and its line break's cell (merged) or a blank line's
    // cell: no more boxes than rows built, far fewer than the note's rows.
    assert!(
        function.len() <= built.built && built.built * 4 < built.rows,
        "{} boxes for {} rows built of {}",
        function.len(),
        built.built,
        built.rows
    );
    // During a hold and after its release, on still paints.
    a_long_range_tints_only_built_rows(&mut shell);
    a_hold_over_a_long_table(&mut shell);
}

/// Captures of a selection tinted on the drawn rows across every kind of block (a wrapped
/// paragraph, a heading, a list with marks, a quote, a table, a code block, a figure, blank
/// lines, a link whose target is hidden), at a 960 px and a 1920 px wide window.
#[test]
fn a_selection_tint_captures() {
    let words = tint_note();
    for (window, note_width, name) in [
        (
            (960.0, 1080.0),
            380.0,
            "note-editor-tint__01-across-every-block__960x1080",
        ),
        (
            (1920.0, 1080.0),
            1100.0,
            "note-editor-tint__01-across-every-block__1920x1080",
        ),
    ] {
        let mut shell = Shell::with_size(
            "gpui-note-editor-tint-captures",
            Seed::Empty,
            gpui::size(px(window.0), px(window.1)),
        );
        let _art = controls_art(&mut shell);
        NOTE_WIDTH.with(|kept| kept.set(note_width));
        NOTE_HEIGHT.with(|kept| kept.set(920.0));
        let start = words.find("Tonight").unwrap() + 3;
        let end = words.find("Last line").unwrap() + 4;
        super::SHOWN_SELECTION.with(|shown| *shown.borrow_mut() = Some(start..end));
        let pair = show(&mut shell, &words);
        let image = shell.capture_pixels(name);
        // The tint boxes alone cannot tell whether a later fill covered them.
        // Compare spaces, where no glyph can hide the selection colour.
        let space = |shell: &mut Shell, phrase: &str| {
            let at = words.find(phrase).unwrap() + phrase.find(' ').unwrap();
            shell.read_window(|window, cx| {
                pair.note.tint(&words, at..at + 1, window, cx)[0].center()
            })
        };
        let prose = space(&mut shell, "The party");
        let code = space(&mut shell, "let toll");
        let pixel = |p: gpui::Point<gpui::Pixels>| {
            *image.get_pixel(f32::from(p.x) as u32, f32::from(p.y) as u32)
        };
        assert_eq!(pixel(code), pixel(prose), "selection over fenced code");
        assert_ne!(pixel(code), pixel(code + gpui::point(px(160.0), px(0.0))));
        // Scrolled to the end: the figure and the lines after it.
        shell.update(|_, window, cx| {
            let scroll = pair.note.scroll(cx);
            scroll.set_offset(gpui::point(px(0.0), -scroll.max_offset().y));
            window.refresh();
        });
        shell.capture(&name.replace("__01-across-every-block__", "__02-scrolled-to-the-end__"));
        super::SHOWN_SELECTION.with(|shown| *shown.borrow_mut() = None);
        hold_captures(&mut shell, &words, name);
        NOTE_WIDTH.with(|kept| kept.set(520.0));
        NOTE_HEIGHT.with(|kept| kept.set(560.0));
    }
}

/// Captures of holds, the button held: from the open block into the drawn blocks (the text area
/// shows its part, the Reader the rest); in a note at rest (the Reader shows it all); from the
/// open last line up across the figure and the table. `name` is the size's first capture.
fn hold_captures(shell: &mut Shell, words: &str, name: &str) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let line = Type::Prose.line_px() / 2.0;
    // The caret stop of byte `at`, drawn or in the open block.
    let stop = |shell: &mut Shell, note: &NoteHandle, at: usize| {
        shell.inspect(|cx| {
            note.drawn_stops(cx)
                .into_iter()
                .find(|stop| stop.0 == at)
                .map(|(_, x, top, _)| gpui::point(x + px(0.5), top + line))
                .expect("a stop at the byte")
        })
    };
    let capture = |shell: &mut Shell, part: &str| {
        shell.capture(&name.replace("__01-across-every-block__", part));
    };
    // From the open block into the drawn blocks.
    let pair = show(shell, words);
    let open = words.find("The party left").unwrap() + 4;
    pair.reset_note_at(shell, words, open);
    let from = stop(shell, &pair.note, open);
    let to = stop(shell, &pair.note, words.find("Oats").unwrap() + 2);
    shell.mouse(Down, from, none);
    shell.mouse(Move, to, none);
    capture(shell, "__03-hold-from-the-open-block__");
    shell.mouse(Up, to, none);
    // In a note at rest.
    let pair = show(shell, words);
    let from = stop(shell, &pair.note, words.find("The party left").unwrap() + 4);
    shell.mouse(Down, from, none);
    shell.mouse(Move, to, none);
    capture(shell, "__04-hold-at-rest__");
    shell.mouse(Up, to, none);
    // From the open last line up across the figure and the table, to the highest row shown.
    let pair = show(shell, words);
    let last = words.find("Last line").unwrap() + 2;
    pair.reset_note_at(shell, words, last);
    let note = pair.note.clone();
    shell.update(move |_, window, cx| {
        let scroll = note.scroll(cx);
        scroll.set_offset(gpui::point(px(0.0), -scroll.max_offset().y));
        window.refresh();
    });
    let from = stop(shell, &pair.note, last);
    let top = {
        shell.inspect(|cx| {
            let frame = pair.note.scroll(cx).bounds();
            pair.note
                .drawn_stops(cx)
                .into_iter()
                .filter(|stop| stop.2 > frame.top() + line)
                .min_by(|a, b| f32::from(a.2).total_cmp(&f32::from(b.2)))
                .map(|(_, x, top, _)| gpui::point(x + px(0.5), top + line))
                .expect("a row shown")
        })
    };
    shell.mouse(Down, from, none);
    shell.mouse(Move, top, none);
    capture(shell, "__05-hold-across-the-figure-and-the-table__");
    shell.mouse(Up, top, none);
}

/// Whether `range` of `words` cuts no pair the Reader draws (a link, an image, an emphasis, a
/// strong, a strikethrough, a code span: both marks or neither), no table row at its ends and no
/// HTML block at its ends: a parse of its own, for the walks' check after a letter replaced it.
fn cuts_no_pair(words: &str, range: &Range<usize>) -> Result<(), String> {
    use pulldown_cmark::{Event, Tag};
    if range.is_empty() {
        return Ok(());
    }
    let events: Vec<_> = splat_content_ui::note_editor::parse(words).collect();
    let meets = |part: &Range<usize>| part.start < range.end && range.start < part.end;
    let inside = |at: usize, block: &Range<usize>| block.start < at && at < block.end;
    let trimmed =
        |block: &Range<usize>| block.start..block.start + words[block.clone()].trim_end().len();
    for (n, (event, outer)) in events.iter().enumerate() {
        let marks = match event {
            Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            ) => {
                let mut depth = 0;
                let mut inner: Option<Range<usize>> = None;
                for (event, within) in &events[n + 1..] {
                    match event {
                        Event::Start(_) => depth += 1,
                        Event::End(_) if depth == 0 => break,
                        Event::End(_) => depth -= 1,
                        _ => {}
                    }
                    inner = Some(inner.map_or(within.clone(), |inner| {
                        inner.start.min(within.start)..inner.end.max(within.end)
                    }));
                }
                let inner = inner.unwrap_or(outer.end..outer.end);
                Some((outer.start..inner.start, inner.end..outer.end))
            }
            Event::Code(_) => {
                let code = &words[outer.clone()];
                let open = code.len() - code.trim_start_matches('`').len();
                let close = (code.len() - code.trim_end_matches('`').len()).min(code.len() - open);
                Some((
                    outer.start..outer.start + open,
                    outer.end - close..outer.end,
                ))
            }
            Event::Start(Tag::HtmlBlock) => {
                let block = trimmed(outer);
                if inside(range.start, &block) || inside(range.end, &block) {
                    return Err(format!("ends inside the HTML block {block:?}"));
                }
                None
            }
            Event::Start(Tag::Table(_)) => {
                let table = trimmed(outer);
                for at in [range.start, range.end] {
                    let start = words[..at]
                        .rfind('\n')
                        .map_or(0, |n| n + 1)
                        .max(table.start);
                    let end = words[at..]
                        .find('\n')
                        .map_or(words.len(), |n| at + n)
                        .min(table.end);
                    if inside(at, &table) && start < at && at < end {
                        return Err(format!("ends inside the table row {start}..{end}"));
                    }
                }
                None
            }
            _ => None,
        };
        if let Some((open, close)) = marks
            && (meets(&open) || meets(&close))
            && !(range.start <= open.start && close.end <= range.end)
        {
            return Err(format!("holds one mark of the pair {open:?}, {close:?}"));
        }
    }
    Ok(())
}

/// The third review's faults of the first build, each a case. (1) A drag from an open table's
/// row to a point below, slow (a paint after each event) or fast (all before one paint), gives
/// one range: the anchor to the byte under the point on the frame before the release, taken by
/// the release's rule; a letter replaces exactly it. (2) A scroll between two presses, with the
/// first press's button held or after its release, makes the second press a first press: a caret
/// at the byte the pointer shows. (3) A second press on a word beside a link acts on that word,
/// slow, before a paint, and with a hover after; quiet frames after it work out nothing. (4) A
/// key during a hold acts on the whole range (Copy).
#[test]
fn the_held_pointer_review_cases() {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let mut shell = Shell::new("gpui-note-editor-held-review", Seed::Campaign);
    // (1)
    let words = "| Name | Where |\n| --- | --- |\n| Wolf | Beside the narrow river below the distant gate |\n| Oak | Field |\n\nThe ferryman waits.";
    let pair = show(&mut shell, words);
    let note = pair.note.clone();
    let anchor = words.find("Name").unwrap() + 2;
    for dy in (30..134).step_by(8) {
        let mut ranges = Vec::new();
        for fast in [false, true] {
            pair.reset_note_at(&mut shell, words, anchor);
            let (from, to, seat) = {
                shell.inspect(|cx| {
                    let bounds = note.bounds_at(anchor, cx).expect("the open table");
                    let frame = note.scroll(cx).bounds();
                    let to =
                        gpui::point(frame.left() + px(46.0), bounds.center().y + px(dy as f32));
                    (
                        gpui::point(bounds.left(), bounds.center().y),
                        to,
                        note.model(cx, |model| model.seat().map(|seat| seat.range())),
                    )
                })
            };
            let head = stop_under(&mut shell, &note, to);
            if fast {
                mouse_batch(&mut shell, Left, &[(Down, from), (Move, to), (Up, to)]);
            } else {
                shell.mouse(Down, from, none);
                shell.mouse(Move, to, none);
                shell.mouse(Up, to, none);
            }
            let wanted = {
                shell.inspect(|cx| {
                    note.model(cx, |model| {
                        let drawn = model.drawn_range(anchor, head, seat);
                        (drawn.range(), drawn.reversed())
                    })
                })
            };
            let (now, selection, reversed) = pair.state(&mut shell, Which::Note);
            assert_eq!(now, words);
            assert_eq!(
                (selection.clone(), reversed),
                wanted,
                "(1) dy {dy}, fast {fast}: the byte under the point before the release"
            );
            shell.type_text("Q");
            assert_eq!(
                pair.note_text(&mut shell),
                format!("{}Q{}", &words[..selection.start], &words[selection.end..]),
                "(1) dy {dy}, fast {fast}: a letter replaces exactly the range"
            );
            shell.press("ctrl-z");
            assert_eq!(pair.note_text(&mut shell), words);
            ranges.push(selection);
        }
        assert_eq!(ranges[0], ranges[1], "(1) dy {dy}: slow and fast agree");
    }
    // (2)
    let words: String = (0..75)
        .map(|n| format!("Lantern{n} on the riverbank.\n\n"))
        .collect();
    for before_release in [true, false] {
        let pair = show(&mut shell, &words);
        pair.reset_note_at(&mut shell, &words, 0);
        let at = shell.inspect(|cx| {
            let bounds = pair.note.bounds_at(2, cx).expect("the first row");
            gpui::point(bounds.left(), bounds.center().y)
        });
        shell.mouse(Down, at, none);
        if !before_release {
            shell.mouse(Up, at, none);
        }
        let mut shown = None;
        for by in [-23., -4., -4., -4., -4., -4., -4., -4.] {
            shell.scroll(
                at,
                gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by))),
                none,
            );
            shown = shell
                .unique_text(|text, bounds| {
                    text.starts_with("Lantern")
                        && !text.starts_with("Lantern0 ")
                        && bounds.contains(&at)
                })
                .map(|(text, _)| text);
            if shown.is_some() {
                break;
            }
        }
        let shown = shown.expect("another row under the pointer");
        let expected = words.find(&shown).unwrap() + 2;
        if before_release {
            shell.mouse(Up, at, none);
        }
        shell.click_at_count(at, 2);
        assert_eq!(
            pair.note_selection(&mut shell),
            expected..expected,
            "(2) a scroll {} the first release: the second press is a first press at {shown:?}",
            if before_release { "before" } else { "after" }
        );
    }
    // (3)
    let words = "A quiet start.\n\nThe [map](https://example.org/maps/river) shows the ford today.\n\nLast line.";
    let ford = words.find("ford").unwrap();
    let pair = show(&mut shell, words);
    let note = pair.note.clone();
    for mode in ["slow", "before a paint", "with a hover after"] {
        pair.reset_note_at(&mut shell, words, 0);
        let at = {
            shell.inspect(|cx| {
                let (_, x, top, _) = note
                    .drawn_stops(cx)
                    .into_iter()
                    .find(|stop| stop.0 == ford + 1)
                    .expect("a stop in ford");
                gpui::point(x + px(0.25), top + Type::Prose.line_px() / 2.0)
            })
        };
        let parts = [
            Burst::Down(at, 1),
            Burst::Up(at, 1),
            Burst::Down(at, 2),
            Burst::Up(at, 2),
        ];
        if mode == "slow" {
            for part in parts {
                shell.pointer_batch(part.batched());
            }
        } else {
            let mut batch: Vec<_> = parts.into_iter().flat_map(Burst::batched).collect();
            if mode == "with a hover after" {
                batch.push(crate::gui::harness::Batched::Input(pointer::moved(
                    gpui::point(at.x + px(48.0), at.y),
                    None,
                    none,
                )));
            }
            shell.pointer_batch(batch);
        }
        assert_eq!(
            pair.note_selection(&mut shell),
            ford..ford + 4,
            "(3) {mode}: the second press selects ford"
        );
        let (pointed, asked) = (super::POINTED.get(), super::FRAMES_ASKED.get());
        for _ in 0..30 {
            shell.display_frame(std::time::Duration::from_secs_f64(1.0 / 60.0));
        }
        assert_eq!(
            (super::POINTED.get(), super::FRAMES_ASKED.get()),
            (pointed, asked),
            "(3) {mode}: quiet frames after it work out nothing"
        );
        shell.type_text("Q");
        assert_eq!(
            pair.note_text(&mut shell),
            format!("{}Q{}", &words[..ford], &words[ford + 4..]),
            "(3) {mode}: a letter replaces the word"
        );
        shell.press("ctrl-z");
    }
    // (4) A key during a hold ends it first, so the key acts on the whole range: Ctrl+C copies
    // the range's source, not only its part in the open block.
    let words = "Ash and elm by the gate.\n\nOats from the mill.\n\nThe end.";
    let pair = show(&mut shell, words);
    pair.reset_note_at(&mut shell, words, 3);
    let note = pair.note.clone();
    let holding = |shell: &mut Shell| shell.inspect(|cx| note.model(cx, |model| model.holding()));
    let from = {
        shell.inspect(|cx| {
            let bounds = note.bounds_at(3, cx).expect("the open block");
            gpui::point(bounds.left(), bounds.center().y)
        })
    };
    let oats = drawn(&mut shell, "Oats from");
    let to = gpui::point(oats.left() + px(20.0), oats.center().y);
    let head = stop_under(&mut shell, &note, to);
    shell.mouse(Down, from, none);
    shell.mouse(Move, to, none);
    assert!(holding(&mut shell), "(4) a hold");
    shell.press("ctrl-c");
    let copied = shell.clipboard_text();
    assert_eq!(
        copied.as_deref(),
        Some(&words[3..head]),
        "(4) Copy during a hold copies the whole range"
    );
    assert!(!holding(&mut shell), "(4) the key ended the hold");
    shell.mouse(Up, to, none);
    assert_eq!(
        pair.note_selection(&mut shell),
        3..head,
        "(4) the release after it changes nothing more"
    );
    // (5) to (8): the review of the frozen hold.
    a_waiting_click_keeps_its_release(&mut shell);
    a_blur_ends_a_hold_at_rest(&mut shell);
    each_key_ends_an_open_hold(&mut shell);
    the_clip_survives_a_blink(&mut shell);
}

/// Item 2 of the review: a click that waited for a paint keeps the place of its release: a move with the button up after it is a hover.
fn a_waiting_click_keeps_its_release(shell: &mut Shell) {
    use crate::gui::harness::Batched;
    let words = (0..80)
        .map(|n| format!("Lantern{n} and the ferryman.\n\n"))
        .collect::<String>();
    let pair = show(shell, &words);
    let mut samples = Vec::new();
    for hover in [false, true] {
        pair.reset_note_at(shell, &words, 0);
        shell.update(|_, window, cx| {
            pair.note.scroll(cx).set_offset(gpui::point(px(0.), px(0.)));
            window.refresh();
        });
        let row = drawn(shell, "Lantern2 and");
        let at = gpui::point(row.left() + px(30.), row.center().y);
        let first = drawn(shell, "Lantern1 and").center();
        let mut events: Vec<_> = [
            Burst::Down(first, 1),
            Burst::Up(first, 1),
            Burst::Down(at, 1),
            Burst::Up(at, 1),
        ]
        .into_iter()
        .flat_map(Burst::batched)
        .collect();
        if hover {
            events.push(Batched::Input(pointer::hover(gpui::point(
                at.x + px(75.),
                at.y,
            ))));
        }
        shell.pointer_batch(events);
        let selection = pair.note_selection(shell);
        shell.type_text("Q");
        samples.push((selection, pair.note_text(shell)));
    }
    assert!(samples[0].0.is_empty(), "the control is a click");
    assert_eq!(
        samples[1].0,
        samples[0].0,
        "a hover after the button came up changed the click into a selection; typed result starts {:?}",
        &samples[1].1[..120]
    );
    assert_eq!(samples[0].1, samples[1].1);
}

/// Compare the selection from the gesture and the words after replacing it.
fn same_pointer_edit(
    pair: &Pair,
    shell: &mut Shell,
    words: &str,
    message: &str,
    gesture: impl Fn(&mut Shell, Which),
) {
    let [plain, note] = pair.replay(shell, Which::Plain, words, 0..0, |shell, which| {
        gesture(shell, which);
        let selected = pair.state(shell, which).1;
        shell.type_text("Q");
        (selected, pair.state(shell, which).0)
    });
    assert_eq!(note, plain, "{message}");
}

/// Rule 1: a double press inside `12.50` in the open block selects what the library text area selects (`12`).
fn a_double_press_in_a_price(shell: &mut Shell) {
    let words = "Price 12.50 at the ford.";
    let pair = show(shell, words);
    same_pointer_edit(
        &pair,
        shell,
        words,
        "double press inside the integer part of the price",
        |shell, which| {
            let at = shell.inspect(|cx| {
                let input = pair.input(which, cx);
                let bounds = input.read(cx).range_to_bounds(&(7..7)).unwrap();
                gpui::point(bounds.left(), bounds.center().y)
            });
            shell.click_at_count(at, 1);
            shell.click_at_count(at, 2);
        },
    );
}

/// Item 3 of the review: in a note at rest (no text area has the keyboard), the keyboard leaving the frame while the editor is hidden ends the hold.
fn a_blur_ends_a_hold_at_rest(shell: &mut Shell) {
    let words = "At the ford.\n\nThe ferryman waits.";
    let pair = show(shell, words);
    let a = drawn(shell, "At the ford.").center();
    let b = drawn(shell, "The ferryman waits.").center();
    shell.hold_and_move(a, b);
    let state = |shell: &mut Shell| {
        shell.read_window(|window, cx| {
            (
                pair.note.model(cx, |m| (m.holding(), m.seat())),
                pair.note.focused(window, cx),
            )
        })
    };
    assert_eq!(state(shell), ((true, None), true));
    let view = shell.update(|root, window, cx| {
        let view = root.pages.reader.preview.take().unwrap();
        pair.plain.focus(window, cx);
        cx.notify();
        view
    });
    shell.mouse(crate::gui::harness::MouseInput::Up, b, Default::default());
    shell.update_and_notify(move |root| root.pages.reader.preview = Some(view));
    assert!(!state(shell).1, "focus left the note");
    assert!(
        !state(shell).0.0,
        "the frame lost focus with a drag still held"
    );
    // A keystroke anywhere in the window while the editor is hidden (a bound key the note does
    // not take, as Ctrl+J that closes the Notes panel): the hold ends, before the key acts.
    let pair = show(shell, words);
    shell.hold_and_move(a, b);
    let holding =
        |shell: &mut Shell| shell.inspect(|cx| pair.note.model(cx, |model| model.holding()));
    assert!(holding(shell), "a hold in a note at rest");
    let view = shell.update(move |root, _, cx| {
        let view = root.pages.reader.preview.take().unwrap();
        cx.notify();
        view
    });
    shell.press("ctrl-j");
    shell.mouse(crate::gui::harness::MouseInput::Up, b, Default::default());
    shell.update_and_notify(move |root| root.pages.reader.preview = Some(view));
    assert!(!holding(shell), "a keystroke in the window ended the hold");
}

/// Rule 1: a second press held and dragged keeps the first word whole, as in the library text area.
fn a_held_double_press_keeps_its_word(shell: &mut Shell) {
    let words = "Ash ferryman waits here.";
    let pair = show(shell, words);
    same_pointer_edit(
        &pair,
        shell,
        words,
        "the second press was held and dragged",
        |shell, which| {
            let (start, end) = shell.inspect(|cx| {
                let input = pair.input(which, cx);
                let at = |i| {
                    let bounds = input.read(cx).range_to_bounds(&(i..i)).unwrap();
                    gpui::point(bounds.left(), bounds.center().y)
                };
                (at(7), at(17))
            });
            shell.click_at_count(start, 1);
            for part in [Burst::Down(start, 2), Burst::Move(end), Burst::Up(end, 2)] {
                shell.pointer_batch(part.batched());
            }
        },
    );
}

/// Rule 1: a drag to the right of a soft-wrapped row of the open block ends at the byte the library text area gives (the next row’s first byte).
fn a_drag_right_of_a_wrapped_row(shell: &mut Shell) {
    let words = "The ferryman waits at the ford. ".repeat(8);
    let pair = show(shell, &words);
    pair.match_plain_wrap(shell);
    same_pointer_edit(
        &pair,
        shell,
        &words,
        "replacing the first wrapped line from the same character",
        |shell, which| {
            let (from, to) = shell.inspect(|cx| {
                let input = pair.input(which, cx);
                let input = input.read(cx);
                let first = input.range_to_bounds(&(3..3)).unwrap();
                let frame = input.input_bounds();
                let pos = gpui::point(frame.right() - px(0.5), first.center().y);
                (gpui::point(first.left(), first.center().y), pos)
            });
            shell.hold_and_move(from, to);
            shell.mouse(crate::gui::harness::MouseInput::Up, to, Default::default());
        },
    );
}

/// Ruling (a stated limit): a paint during a hold visits every hit of the rows built; a table is one row of the document and is built whole, so a hold that touches a table of 2,000 rows visits about 2,000 hits a paint, and a short table a few.
fn a_hold_over_a_long_table(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let mut counts = Vec::new();
    for rows in [20, 2000] {
        let words = format!(
            "At the ford.\n\n| Item | Count |\n|---|---|\n{}\nThe end.",
            "| Long rope and the other gear of the ferry | 14 |\n".repeat(rows)
        );
        let pair = show(shell, &words);
        let from = drawn(shell, "At the ford.").center();
        let to = shell
            .expect_text(Query::under(
                "table-cell-1-0",
                "Long rope and the other gear of the ferry",
            ))
            .center();
        shell.mouse(Down, from, Default::default());
        shell.mouse(Move, to, Default::default());
        assert!(shell.inspect(|cx| pair.note.model(cx, |m| m.holding())));
        let count = || super::TINT_VISITS.get();
        counts.push(shell.frame_work(1, count));
        shell.mouse(Up, to, Default::default());
        let before = count();
        shell.frame_cost(2);
        assert_eq!(count(), before, "release ended the tint");
    }
    // The limit as it is: a short table is a few visits a paint; one of 2,000 rows is one visit
    // for each of its rows (it is built whole), and no more.
    assert!(
        counts[0] < 100 && (2000..2100).contains(&counts[1]),
        "a still paint during a hold visits each hit of the rows built once: {counts:?}"
    );
}

/// Each key during a hold from the open block ends the hold, and the release after it changes nothing.
fn each_key_ends_an_open_hold(shell: &mut Shell) {
    let words = "At the ford.\n\nThe ferryman waits.";
    let pair = show(shell, words);
    for key in [
        "Q",
        "left",
        "shift-right",
        "ctrl-a",
        "ctrl-c",
        "ctrl-x",
        "ctrl-v",
        "ctrl-z",
        "escape",
        "tab",
        "enter",
        "ctrl-b",
    ] {
        pair.reset_note_at(shell, words, 3);
        let from = shell.inspect(|cx| {
            let b = pair.note.bounds_at(3, cx).unwrap();
            gpui::point(b.left(), b.center().y)
        });
        let to = drawn(shell, "The ferryman").center();
        shell.hold_and_move(from, to);
        let note = pair.note.clone();
        let held = |shell: &mut Shell| shell.inspect(|cx| note.model(cx, |m| m.holding()));
        assert!(held(shell), "{key} setup");
        if key == "Q" {
            shell.type_text("Q");
        } else {
            shell.press(key);
        }
        assert!(!held(shell), "{key} did not end the held range");
        let after = pair.state(shell, Which::Note);
        shell.mouse(crate::gui::harness::MouseInput::Up, to, Default::default());
        assert_eq!(pair.state(shell, Which::Note), after, "release after {key}");
    }
}

/// A hold over a long note tints only the rows built on a still paint, and nothing after the release.
fn a_long_range_tints_only_built_rows(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let words = format!(
        "Start here.\n\n{}The ferryman waits at the final gate.",
        "Lanterns mark the path to the river.\n\n".repeat(2800)
    );
    let pair = show(shell, &words);
    pair.reset_note_at(shell, &words, 0);
    shell.update(|_, window, cx| {
        let scroll = pair.note.scroll(cx);
        scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y));
        window.refresh();
    });
    let last = drawn(shell, "The ferryman waits at the final gate.");
    let from = gpui::point(last.left() + px(8.), last.center().y);
    let to = gpui::point(last.right() - px(12.), last.center().y);
    shell.mouse(Down, from, gpui::Modifiers::shift());
    shell.mouse(Move, to, gpui::Modifiers::shift());
    let before = pair.note_selection(shell);
    assert!(before.start == 0 && before.end >= 100_000, "{before:?}");
    let measure = |shell: &mut Shell| shell.frame_work(1, || super::TINT_VISITS.get());
    let held = measure(shell);
    assert!(held > 0 && held < 300, "{held} hits per still frame");
    shell.mouse(Up, to, gpui::Modifiers::shift());
    assert_eq!(pair.note_selection(shell), before);
    assert_eq!(measure(shell), 0);
    eprintln!(
        "{} selected bytes; {held} tint hit visits per still frame, 0 after release",
        before.len()
    );
}

/// During a hold the text area shows exactly the clip of the selection, also after its caret blinks and it is notified.
fn the_clip_survives_a_blink(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let words = "First paragraph.\n\nMiddle seat\ncontinues here.\n\nLast paragraph.";
    let pair = show(shell, words);
    let middle = words.find("Middle").unwrap();
    let last = words.find("Last").unwrap();
    for (from, to) in [
        (5, 1),
        (last + 1, last + 8),
        (last + 8, 1),
        (middle + 3, 3),
        (middle + 4, middle + 11),
    ] {
        pair.reset_note_at(shell, words, middle);
        let (a, b) = shell.inspect(|cx| {
            let stops = pair.note.drawn_stops(cx);
            let at = |i| {
                let (_, x, top, _) = stops.iter().find(|s| s.0 == i).unwrap();
                gpui::point(*x + px(0.1), *top + Type::Prose.line_px() / 2.)
            };
            (at(from), at(to))
        });
        shell.mouse(Down, a, Default::default());
        shell.mouse(Move, b, Default::default());
        let before = pair.state(shell, Which::Note);
        let note = pair.note.clone();
        let clip = |shell: &mut Shell| {
            shell.update(|_, _, cx| {
                let field = note.input(cx);
                let wanted = note.model(cx, |m| (m.holding(), m.view().unwrap().selection));
                let shown = field.read(cx).selected_range();
                assert!(wanted.0);
                assert_eq!(shown, wanted.1.range());
                assert_eq!(field.read(cx).is_selection_reversed(), wanted.1.reversed());
                field.update(cx, |_, cx| cx.notify());
            });
        };
        clip(shell);
        shell.wait(std::time::Duration::from_millis(1600));
        clip(shell);
        assert_eq!(pair.state(shell, Which::Note), before);
        shell.mouse(Up, b, Default::default());
        assert_eq!(pair.state(shell, Which::Note), before);
    }
}

/// D1, D3 and D7 on the markup fixture, in both forms: drags across every kind of block and
/// outside the text, and bursts (a press, its moves and its release quicker than a frame), each
/// step agreeing with the plain editor (`walk_drag_seeds`).
#[test]
fn drags_and_bursts_across_blocks_agree_with_the_plain_editor() {
    let mut shell = editor_shell("gpui-note-editor-walk-markup");
    walk_drag_seeds(&mut shell, &forms(), WALK_DRAG_SEEDS);
}

/// Rule 1 of the pointer on each kind of English text the hit test must equal (letters with
/// accents of their own, ligatures, a tab, blank lines and rows, a text's ends, an empty block,
/// a word past the word rule, a task's source): a click, a double and a triple press, a Shift
/// click and a drag of each, from beside a byte's caret place, give what the library text area
/// gives; and a click at each pixel across a ligature word does.
#[test]
fn each_gesture_on_each_kind_of_letter_agrees_with_the_plain_editor() {
    let mut shell = editor_shell("gpui-note-editor-letters");
    let pair = show(&mut shell, "Ready.");
    pair.match_plain_wrap(&mut shell);
    for (words, a) in [
        ("The official office sells fish.", 4),
        ("Élan déjà à côté.", 0),
    ] {
        for dx in 0..36 {
            let [note, plain] = click_right_of(&pair, &mut shell, words, a, dx as f32);
            assert_eq!(note, plain, "{words:?}: a click {dx} px right of byte {a}");
        }
    }
    let mut bad = Vec::new();
    let mut total = 0;
    let cases = [
        ("multi", "Élan déjà à côté.".to_owned(), vec![0, 2, 6, 10]),
        (
            "ligature",
            "The official office sells fish.".to_owned(),
            vec![4, 5, 6, 7, 14, 15, 16, 27],
        ),
        ("tab", "Pay\tthe toll.".to_owned(), vec![2, 3, 4, 5]),
        (
            "blank-line",
            "```\nA\n   \n\nB\n```".to_owned(),
            vec![6, 7, 9, 10],
        ),
        ("ends", "First and last.".to_owned(), vec![0, 14, 15]),
        ("empty", String::new(), vec![0]),
        (
            "wrap-blank",
            "Ferry road with blanks   ".repeat(4),
            vec![24, 30, 52, 56, 75],
        ),
        ("long-word", "a".repeat(275), vec![1, 126, 128, 137]),
        (
            "task-source",
            "- [ ] Pay the ferryman.".to_owned(),
            vec![2, 3, 4],
        ),
    ];
    for (name, words, bytes) in cases {
        // A fixed distance from a caret must cross the same letters in both editors.
        // The blank lines are in a fenced code block, whose spaces are monospaced.
        let pair = if words.starts_with("```") {
            show_with_plain_type(&mut shell, &words, Type::Mono)
        } else {
            show(&mut shell, &words)
        };
        pair.match_plain_wrap(&mut shell);
        for a in bytes {
            assert!(words.is_char_boundary(a), "{name} at {a}");
            for kind in 0..9 {
                let samples = pair.replay(&mut shell, Which::Note, &words, a..a, |shell, which| {
                    let (start, end, width) = shell.inspect(|cx| {
                        let input = pair.input(which, cx);
                        let input = input.read(cx);
                        let caret = input.range_to_bounds(&(a..a)).unwrap();
                        let frame = input.input_bounds();
                        let p = gpui::point(caret.left() + px(1.0), caret.center().y);
                        let x = match kind {
                            4 => p.x + px(1.),
                            5 => frame.left() + px(0.25),
                            6 => frame.right() - px(0.25),
                            _ => (p.x + px(18.)).min(frame.right() - px(0.25)),
                        };
                        (p, gpui::point(x, p.y), frame.size.width)
                    });
                    let count = match kind {
                        1 | 7 => 2,
                        2 | 8 => 3,
                        _ => 1,
                    };
                    if kind == 3 {
                        shell.click_at_with(
                            start,
                            gpui::Modifiers {
                                shift: true,
                                ..Default::default()
                            },
                        );
                    } else if kind <= 2 {
                        for n in 1..=count {
                            shell.click_at_count(start, n);
                        }
                    } else {
                        for n in 1..count {
                            shell.click_at_count(start, n);
                        }
                        for part in [
                            Burst::Down(start, count),
                            Burst::Move(end),
                            Burst::Up(end, count),
                        ] {
                            shell.pointer_batch(part.batched());
                        }
                    }
                    let (_, r, rev) = pair.state(shell, which);
                    shell.type_text("Q");
                    (r, rev, pair.state(shell, which).0, width)
                });
                total += 1;
                if samples[0] != samples[1] {
                    bad.push(format!(
                        "{name} byte {a} kind {kind}: note {:?}, native {:?}",
                        samples[0], samples[1]
                    ));
                }
            }
        }
    }
    eprintln!("{} mismatches in {total} gestures", bad.len());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn an_editor_at_rest_watches_no_key() {
    let mut shell = Shell::new("gpui-review-observer", Seed::Empty);
    let words = "The gate.\n\nAt the ford.";
    let pair = show(&mut shell, words);
    pair.reset(&mut shell, Which::Plain, words, 0..0, false);
    // All callbacks for one physical key, including the app's other note editors.
    let count = |shell: &mut Shell| {
        super::moves::KEYSTROKES.set(0);
        shell.type_text("k");
        super::moves::KEYSTROKES.get()
    };
    let initial = count(&mut shell);
    let kept = shell.update(|_, window, cx| {
        (0..30)
            .map(|_| NoteHandle::new("", window, cx))
            .collect::<Vec<_>>()
    });
    assert_eq!(initial, 0, "an editor at rest watches no key");
    assert_eq!(
        count(&mut shell),
        initial,
        "thirty editors at rest watch no key"
    );
    drop(kept);
    shell.settle();
    assert_eq!(count(&mut shell), initial);
    assert_eq!(
        pair.state(&mut shell, Which::Plain).0,
        format!("kkk{words}")
    );
    assert_eq!(pair.note_text(&mut shell), words);
    // Compose in the foreign editor, then send a bound key while the marked text is open.
    let input = pair.plain.input();
    shell.update(move |_, window, cx| {
        input.update(cx, |i, cx| {
            i.replace_and_mark_text_in_range(None, "é", None, window, cx)
        })
    });
    shell.press("right");
    let input = pair.plain.input();
    shell.update(move |_, window, cx| {
        input.update(cx, |i, cx| i.replace_text_in_range(None, "東", window, cx))
    });
    assert!(pair.state(&mut shell, Which::Plain).0.contains('東'));
    assert_eq!(pair.note_text(&mut shell), words);
}

#[test]
fn a_hover_after_a_press_lost_while_hidden_opens_nothing() {
    use crate::gui::harness::{
        Batched,
        MouseInput::{Down, Up},
    };
    let mut shell = Shell::new("gpui-review-hidden-press", Seed::Empty);
    let words = "At the ford.\n\nThe ferryman waits.";
    let pair = show(&mut shell, words);
    let at = drawn(&mut shell, "The ferryman waits.").center();
    shell.mouse(Down, at, Default::default());
    let view = shell.update(|root, window, cx| {
        let view = root.pages.reader.preview.take().unwrap();
        pair.plain.focus(window, cx);
        cx.notify();
        view
    });
    shell.mouse(Up, at, Default::default());
    shell.update_and_notify(move |root| root.pages.reader.preview = Some(view));
    shell.pointer_batch(vec![Batched::Input(pointer::hover(at))]);
    let state = shell.read_window(|window, cx| {
        (
            pair.note.model(cx, |m| m.seat()),
            pair.note.focused(window, cx),
        )
    });
    assert_eq!(
        state,
        (None, false),
        "a passive hover after the lost press cannot open or focus a block"
    );
}

/// A press in a page's host around its note editor (`frame`: the host's text bounds) left,
/// right, above or below the rows, and one on the host's scroll bar, keeps the caret, each from
/// the caret at the window's start; the selection and the scroll are put back after each.
/// `own`: the edges where that point is the note's own, as on `main` (the room below the last
/// block puts the caret at the note's end; the open block's text area takes a press in it).
pub(crate) fn a_press_in_the_hosts_padding_keeps_the_caret(
    shell: &mut Shell,
    note: &NoteHandle,
    frame: gpui::Bounds<gpui::Pixels>,
    host: &str,
    own: &[&str],
) {
    let mut moved = Vec::new();
    for name in ["left", "right", "above", "below", "bar"]
        .into_iter()
        .filter(|name| !own.contains(name))
    {
        let (kept, offset, first) = shell.inspect(|cx| {
            (
                note.read(cx).selection,
                note.scroll(cx).offset(),
                note.window(cx).start,
            )
        });
        shell.update(|_, window, cx| {
            note.set_caret(first, window, cx);
            note.focus(window, cx);
        });
        let (row, column) =
            shell.inspect(|cx| (note.bounds_at(first, cx).unwrap(), note.scroll(cx).bounds()));
        let y = row.center().y;
        let at = match name {
            "left" => gpui::point(frame.left() + px(0.75), y),
            "right" => gpui::point(frame.right() - px(0.75), y),
            "above" => gpui::point(row.left() + px(2.), frame.top() + px(0.25)),
            "below" => gpui::point(row.left() + px(2.), frame.bottom() - px(0.25)),
            _ => gpui::point(column.right() - px(1.), column.center().y),
        };
        shell.click_at(at);
        let after = shell.inspect(|cx| note.read(cx).selection);
        if after != (first..first) {
            moved.push(format!(
                "{name}: {at:?} in {frame:?} gave {after:?}, not {first}"
            ));
        }
        shell.update(|_, window, cx| {
            note.select(kept, window, cx);
            note.scroll(cx).set_offset(offset);
            window.refresh();
        });
    }
    assert!(
        moved.is_empty(),
        "{host}: a press around the rows keeps the caret:\n{}",
        moved.join("\n")
    );
}

/// A click `dx` px right of byte `a`'s caret place in each editor, holding `words` with the
/// keyboard: the selection each gave, the note's first.
fn click_right_of(
    pair: &Pair,
    shell: &mut Shell,
    words: &str,
    a: usize,
    dx: f32,
) -> [Range<usize>; 2] {
    pair.replay(shell, Which::Note, words, 0..0, |shell, which| {
        let point = shell.inspect(|cx| {
            let input = pair.input(which, cx);
            let caret = input
                .read(cx)
                .range_to_bounds(&(a..a))
                .expect("a caret place");
            gpui::point(caret.left() + px(dx), caret.center().y)
        });
        shell.click_at(point);
        pair.state(shell, which).1
    })
}

/// Hit the same glyphs in both controls, including shaped text and both sides of a wrap.
#[test]
fn open_block_pointer_matches_the_text_area() {
    use unicode_segmentation::UnicodeSegmentation as _;
    let mut shell = editor_shell("gpui-note-editor-hit-limits");
    let pair = show(&mut shell, "Ready.");
    pair.match_plain_wrap(&mut shell);
    let mut differences = Vec::new();
    for (words, a) in [
        ("At 👩\u{200d}🚀 camp.", 3),
        ("A e\u{301}lan ends.", 2),
        ("A नमस्ते end.", 2),
        ("A אבגד end.", 2),
    ] {
        let boundaries: Vec<_> = words
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .chain([words.len()])
            .collect();
        for dx in 0..60 {
            let [note, plain] = click_right_of(&pair, &mut shell, words, a, dx as f32);
            assert!(
                boundaries.contains(&note.start),
                "{words:?} +{dx}px: {note:?} splits a grapheme"
            );
            if note != plain {
                differences.push(format!("{words:?} +{dx}px: note {note:?}, plain {plain:?}"));
            }
        }
    }

    // All three clicks have the same byte. Only the side of the wrap changes.
    let words = "The ferryman waits at the ford. ".repeat(8);
    let [note, plain] = pair.replay(&mut shell, Which::Note, &words, 0..0, |shell, which| {
        let (end, start) = shell.inspect(|cx| {
            let input = pair.input(which, cx);
            let input = input.read(cx);
            let first = input.range_to_bounds(&(3..3)).unwrap();
            let y = first.center().y;
            (
                gpui::point(input.input_bounds().right() - px(0.5), y),
                gpui::point(
                    input.input_bounds().left() + px(0.5),
                    y + input.line_height().unwrap(),
                ),
            )
        });
        [end, start, end].map(|point| {
            shell.click_at(point);
            let selected = pair.state(shell, which).1;
            let on_row = shell.inspect(|cx| {
                let input = pair.input(which, cx);
                let caret = input
                    .read(cx)
                    .prepaint_caret_geometry()
                    .unwrap()
                    .cursor_bounds();
                caret.top() <= point.y && point.y < caret.bottom()
            });
            (selected, on_row)
        })
    });
    if note != plain || !note.iter().all(|(at, on_row)| *on_row && at == &note[0].0) {
        differences.push(format!("soft wrap: note {note:?}, plain {plain:?}"));
    }
    // Exactly on the left edge of a row's last glyph: the glyph's byte or the row's end.
    for words in ["Pay the fish.", DRAG_NOTE.lines().next().unwrap()] {
        let last = words.len() - 1;
        let note = pair.note.clone();
        pair.reset_note_at(&mut shell, words, 0);
        let (point, expected) = shell.inspect(|cx| {
            let caret = note
                .input(cx)
                .read(cx)
                .range_to_bounds(&(last..last))
                .unwrap();
            let point = gpui::point(caret.left(), caret.center().y);
            (
                point,
                note.input(cx).read(cx).index_for_mouse_position(point).0,
            )
        });
        shell.click_at(point);
        let selected = pair.note_selection(&mut shell);
        assert!(
            selected == (last..last) || selected == (words.len()..words.len()),
            "on the last glyph's edge: {selected:?}"
        );
        if selected != (expected..expected) {
            differences.push(format!("last edge: {selected:?}, expected {expected}"));
        }
    }
    // The exact middle between a glyph's left edge and the next glyph's.
    let words = "The official office sells fish.";
    for a in (0..words.len() - 1).filter(|at| words.is_char_boundary(*at)) {
        let after = a + words[a..].chars().next().map_or(1, char::len_utf8);
        pair.reset_note_at(&mut shell, words, 0);
        let (point, sides, expected) = shell.inspect(|cx| {
            let input = pair.note.input(cx);
            let input = input.read(cx);
            let place = |at: usize| input.range_to_bounds(&(at..at)).map(|caret| caret.left());
            let (left, right) = (place(a).unwrap(), place(after).unwrap());
            let row = input.range_to_bounds(&(a..a)).unwrap().center().y;
            // The next glyph's byte: the last byte whose caret place is the next glyph's.
            let next = (after..words.len())
                .rfind(|at| words.is_char_boundary(*at) && place(*at) == Some(right))
                .unwrap_or(after);
            let point = gpui::point(left + (right - left) / 2.0, row);
            (point, [a, next], input.index_for_mouse_position(point).0)
        });
        shell.click_at(point);
        let selected = pair.note_selection(&mut shell);
        assert!(
            sides.iter().any(|side| (*side..*side) == selected),
            "{words:?}: the middle of byte {a}'s glyph gives one of {sides:?}, not {selected:?}"
        );
        if selected != (expected..expected) {
            differences.push(format!("middle at {a}: {selected:?}, expected {expected}"));
        }
    }
    assert!(
        differences.is_empty(),
        "pointer differences: {differences:#?}"
    );
}

/// A press in the frame of a note at rest, beside its rows (left, right, above): the note
/// takes the keyboard and opens at its start, as focus opens it; below the last block (the
/// room there), the caret goes to the note's end.
#[test]
fn a_press_beside_a_note_at_rest() {
    let words = "At the ford.\n\nThe ferryman waits.";
    for name in ["left", "right", "above", "below"] {
        let mut shell = Shell::new("gpui-review-rest-edges", Seed::Empty);
        let pair = show(&mut shell, words);
        let frame = shell.bounds("Note editor").unwrap();
        let first = drawn(&mut shell, "At the ford.");
        let last = drawn(&mut shell, "The ferryman waits.");
        let at = match name {
            "left" => gpui::point(frame.left() + px(0.75), last.center().y),
            "right" => gpui::point(frame.right() - px(0.75), last.center().y),
            "above" => gpui::point(first.left() + px(2.), frame.top() + px(0.25)),
            _ => gpui::point(last.left() + px(2.), last.bottom() + px(8.)),
        };
        shell.click_at(at);
        let (selected, focused) = shell.read_window(|window, cx| {
            (pair.note.read(cx).selection, pair.note.focused(window, cx))
        });
        let caret = if name == "below" { words.len() } else { 0 };
        assert_eq!(
            (pair.note_text(&mut shell), selected, focused),
            (words.to_owned(), caret..caret, true),
            "a press {name} of a note at rest"
        );
    }
}

#[test]
fn a_key_during_a_press_on_a_control_changes_no_word() {
    use crate::gui::harness::MouseInput::{Down, Up};
    let mut shell = Shell::new("gpui-frozen-box-key", Seed::Empty);
    let pair = show(&mut shell, DRAG_NOTE);
    let mut failed = Vec::new();
    for key in ["escape", "ctrl-c", "ctrl-home", "ctrl-j", "right"] {
        let end = DRAG_NOTE.len();
        pair.reset_note_at(&mut shell, DRAG_NOTE, end);
        let at = shell.bounds(DRAG_TASK).unwrap().center();
        shell.mouse(Down, at, Default::default());
        shell.press(key);
        shell.mouse(Up, at, Default::default());
        let words = pair.note_text(&mut shell);
        if words != DRAG_NOTE {
            failed.push((key, words));
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn a_hover_after_a_press_lost_to_another_field_keeps_its_keys() {
    use crate::gui::harness::MouseInput::{Down, Up};
    let mut shell = Shell::new("gpui-frozen-return-from-field", Seed::Empty);
    let words = "At the ford.\n\nThe ferryman waits.";
    let pair = show(&mut shell, words);
    let spot = drawn(&mut shell, "The ferryman waits.").center();
    shell.mouse(Down, spot, Default::default());
    // Hide just the note. Keep the other text field on screen and focus it.
    let p = pair.plain.clone();
    let pw = pair.plain_words.clone();
    let original = shell.update(move |root, _, cx| {
        let original = root.pages.reader.preview.take().unwrap();
        root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
            let changed = pw.clone();
            TextEditor::new("plain-editor", pw.borrow().clone())
                .handle(&p)
                .name("Plain editor")
                .markdown_source()
                .fill()
                .on_change(move |s, _, _| *changed.borrow_mut() = s.to_owned())
                .into_any_element()
        }));
        cx.notify();
        original
    });
    shell.update(|_, window, cx| {
        pair.plain.focus(window, cx);
        pair.plain.set_caret(0, cx);
    });
    shell.mouse(Up, spot, Default::default());
    assert!(shell.read_window(|window, cx| pair.plain.focused(window, cx)));
    shell.update_and_notify(move |root| root.pages.reader.preview = Some(original));
    assert!(shell.read_window(|window, cx| pair.plain.focused(window, cx)));
    // The mouse returned after release. No button is down.
    shell.update(move |_, window, cx| {
        window.dispatch_event(pointer::hover(spot), cx);
    });
    shell.type_text("Q");
    let n = pair.state(&mut shell, Which::Note);
    let p = pair.state(&mut shell, Which::Plain);
    assert_eq!(
        (n.0, p.0),
        (words.to_owned(), format!("Q{words}")),
        "the focused field gets the letter after a hover"
    );
}

#[test]
fn a_double_press_in_a_long_word_takes_128_letters_on_each_side() {
    let mut shell = Shell::new("gpui-review-word-cap", Seed::Empty);
    let words = "a".repeat(275);
    let pair = show(&mut shell, &words);
    pair.match_plain_wrap(&mut shell);
    let selections = pair.replay(&mut shell, Which::Note, &words, 137..137, |shell, which| {
        let at = shell.inspect(|cx| {
            let f = pair.input(which, cx);
            let b = f.read(cx).range_to_bounds(&(137..137)).unwrap();
            gpui::point(b.left(), b.center().y)
        });
        shell.click_at_count(at, 1);
        shell.click_at_count(at, 2);
        pair.state(shell, which).1
    });
    assert_eq!(selections[1], 9..266);
    assert_eq!(
        selections[0], selections[1],
        "128 characters on either side"
    );
}

/// What the library text area's own left press did (gpui-base `on_mouse_down`, state.rs:2948),
/// now that the editor takes the press: each part that a DM can see, as a case. Its right press
/// is still the text area's own.
#[test]
fn a_press_in_the_open_block_does_what_the_text_areas_press_did() {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let mut shell = Shell::new("gpui-note-editor-press-parts", Seed::Empty);
    let words = "The gate is open.";
    let pair = show(&mut shell, words);
    let note = pair.note.clone();
    let place = |shell: &mut Shell, at: usize| {
        shell.inspect(|cx| {
            let caret = note.bounds_at(at, cx).expect("the open block");
            gpui::point(caret.left() + px(1.0), caret.center().y)
        })
    };
    // (state.rs:2996) The input method's Esc leaves an empty marked range: a press then still
    // places the caret.
    pair.reset_note_at(&mut shell, words, 17);
    shell.update(|_, window, cx| {
        note.compose("é", window, cx);
        note.compose("", window, cx);
    });
    let at = place(&mut shell, 4);
    shell.click_at(at);
    assert_eq!(
        pair.state(&mut shell, Which::Note),
        (words.to_owned(), 4..4, false),
        "a press after the input method's Esc places the caret"
    );
    // (state.rs:2968) A press ends the typing group: elsewhere in the block, and at the caret's
    // own place.
    for (name, to) in [("elsewhere", 4), ("at the caret", words.len() + 2)] {
        pair.reset_note_at(&mut shell, words, 17);
        shell.type_text("ab");
        let at = if to > words.len() {
            shell.inspect(|cx| {
                let caret = note.bounds_at(to, cx).expect("the open block");
                gpui::point(caret.left() + px(4.0), caret.center().y)
            })
        } else {
            place(&mut shell, to)
        };
        shell.click_at(at);
        shell.type_text("cd");
        shell.press("ctrl-z");
        assert_eq!(
            pair.note_text(&mut shell),
            format!("{words}ab"),
            "a press {name} ends the typing group: Undo takes only the letters after it"
        );
    }
    // (state.rs:2978) The window's own text selection does not start at the press.
    pair.reset_note_at(&mut shell, words, 17);
    let at = place(&mut shell, 4);
    shell.mouse(Down, at, none);
    assert!(
        shell.inspect(gpui_component::GlobalState::is_text_selection_suppressed),
        "a press in the open block keeps the window's text selection from starting"
    );
    shell.mouse(Up, at, none);
    // (state.rs:3027, 3071) The editor follows the text area: a right press outside the
    // selection moves the caret there, one inside keeps it, and the menu opens at the release.
    for (name, at, kept) in [("outside", 13, 13..13), ("inside", 6, 4..8)] {
        pair.reset(&mut shell, Which::Note, words, 4..8, false);
        let point = place(&mut shell, at);
        shell.pointer_batch(vec![Down.event(point, none, gpui::MouseButton::Right)]);
        shell.expect_no_target("Paste", "no menu at the press");
        shell.pointer_batch(vec![Up.event(point, none, gpui::MouseButton::Right)]);
        shell.expect_unclipped("Paste");
        shell.expect_unclipped("Select all");
        shell.expect_unclipped("Copy");
        shell.expect_unclipped("Cut");
        assert_eq!(
            shell.shows_text("Select words to cut or copy"),
            kept.is_empty()
        );
        assert_eq!(
            pair.note_selection(&mut shell),
            kept,
            "a right press {name} the selection"
        );
        shell.click("Copy");
        if kept.is_empty() {
            shell.expect_unclipped("Paste");
            shell.press("escape");
        } else {
            shell.expect_no_target("Paste", "Copy closes the menu");
            assert_eq!(shell.clipboard_text().as_deref(), Some("gate"));
        }
    }
    // A switch to Source can leave the same bytes selected. Commands from
    // the earlier presentation must not follow the selection across the switch.
    pair.reset(&mut shell, Which::Note, words, 4..8, false);
    let point = place(&mut shell, 6);
    shell.pointer_batch(vec![Down.event(point, none, Right)]);
    shell.update(|_, window, cx| note.toggle_source(window, cx));
    shell.pointer_batch(vec![Up.event(point, none, Right)]);
    assert_eq!(pair.note_selection(&mut shell), 4..8);
    shell.expect_no_target("Paste", "the menu belonged to Formatted");
    shell.update(|_, window, cx| note.toggle_source(window, cx));
    // (state.rs:3077) A drag that comes back to its press: an empty selection, not reversed.
    pair.reset_note_at(&mut shell, words, 17);
    let (from, back) = (place(&mut shell, 8), place(&mut shell, 4));
    shell.mouse(Down, from, none);
    shell.mouse(Move, back, none);
    shell.mouse(Move, from, none);
    shell.mouse(Up, from, none);
    assert_eq!(
        pair.state(&mut shell, Which::Note),
        (words.to_owned(), 8..8, false),
        "a drag back to its press leaves a caret, not reversed"
    );
}

/// A double or triple press reads its word or line in the text its press is in: the open
/// block's (as its text area holds it) or a drawn block's own source, never across a block's
/// edge. Right of a paragraph's last character, a double press leaves the caret at the
/// paragraph's end and the blank line stays; a triple press takes the paragraph's line.
#[test]
fn a_double_press_reads_its_word_in_its_own_block() {
    let mut shell = Shell::with_size(
        "gpui-note-editor-block-end",
        Seed::Empty,
        gpui::size(px(1200.), px(1300.)),
    );
    let words = "Open gate.\n\nNext room.";
    let pair = show(&mut shell, words);
    // Open: the first paragraph. Drawn: the last one is open, the first is drawn.
    for (place, open_at) in [("open", 2), ("drawn", 14)] {
        for (count, wanted) in [(2, 10..10), (3, 0..10)] {
            pair.reset_note_at(&mut shell, words, open_at);
            let point = if place == "open" {
                shell.inspect(|cx| {
                    let end = pair
                        .note
                        .bounds_at(10, cx)
                        .expect("the open paragraph's end");
                    gpui::point(end.left() + px(10.), end.center().y)
                })
            } else {
                let end = shell
                    .inspect(|cx| pair.note.drawn_point(10, cx))
                    .expect("the drawn paragraph's end");
                let row = drawn(&mut shell, "Open gate.");
                gpui::point(end.x + px(3.), row.center().y)
            };
            for click in 1..=count {
                shell.click_at_count(point, click);
            }
            let selected = pair.note_selection(&mut shell);
            assert_eq!(
                selected, wanted,
                "{place}: press {count} right of a paragraph's end stays in the paragraph"
            );
            shell.type_text("Q");
            let typed = pair.note_text(&mut shell);
            assert!(
                typed.ends_with("\n\nNext room."),
                "{place}: press {count}: the blank line after the paragraph stays: {typed:?}"
            );
        }
    }
}

/// A second press is what the platform's click count says it is: a tremor of the pointer while
/// the first press is held, or a move between the two presses inside the platform's allowance
/// (gpui_platform_linux `DOUBLE_CLICK_DISTANCE`, 5 px), still makes a double press, in the note as in
/// the plain editor.
#[test]
fn a_double_press_is_the_platforms_count() {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let mut shell = Shell::with_size(
        "gpui-note-editor-click-count",
        Seed::Empty,
        gpui::size(px(1200.), px(1300.)),
    );
    let words = "The ferryman waits.";
    let pair = show(&mut shell, words);
    pair.match_plain_wrap(&mut shell);
    for (name, held, second) in [
        ("still", 0., 0.),
        ("a 1 px tremor while held", 1., 1.),
        ("3 px between", 0., 3.),
        ("4 px between", 0., 4.),
        ("5 px between", 0., 5.),
    ] {
        let seen = pair.replay(&mut shell, Which::Note, words, 0..0, |shell, which| {
            let at = shell.inspect(|cx| {
                let input = pair.input(which, cx);
                let caret = input.read(cx).range_to_bounds(&(8..8)).unwrap();
                gpui::point(caret.left() + px(0.5), caret.center().y)
            });
            let moved = |by: f32| gpui::point(at.x + px(by), at.y);
            shell.mouse(Down, at, Default::default());
            if held != 0. {
                shell.mouse(Move, moved(held), Default::default());
            }
            shell.mouse(Up, moved(held), Default::default());
            if second != held {
                shell.pointer_batch(vec![crate::gui::harness::Batched::Input(pointer::hover(
                    moved(second),
                ))]);
            }
            shell.click_at_count(moved(second), 2);
            let selected = pair.state(shell, which);
            shell.type_text("Q");
            (selected, pair.state(shell, which).0)
        });
        assert_eq!(
            seen[0], seen[1],
            "{name}: the note does what the plain editor does"
        );
        assert_eq!(
            seen[0].0.1,
            4..12,
            "{name}: a double press selects the word"
        );
    }
}

/// The link picker (`moves::links`): `[[` opens it at the marks, the words typed after them find
/// notes, and Enter writes the chosen note's link in place of the marks and the words, as one
/// step that one Ctrl+Z takes back. Two notes of one name are two rows, and the link names the
/// one chosen. `Create` makes a note of the words, and its Undo takes the note and the link
/// back, only while each is as Splat left it. `NoteHandle::insert_link` writes a link over the
/// selected words. Escape and a new line close it and leave the
/// words. `/` lists the commands, and `Link a note` turns it into `[[`. Ctrl+K on selected words
/// links them. A key asks the source for the same rows at 5,000 notes and at 20,000.
#[test]
fn the_link_picker() {
    let mut shell = Shell::new("gpui-note-editor-links", Seed::Empty);
    let links = Rc::new(TestLinks::of(&[
        ("Bran", "NPCs/Bran.md"),
        ("Bran", "Places/Bran.md"),
        ("Cinder Wolf", "Creatures/Cinder Wolf.md"),
        ("Dust Mephit", "Creatures/Dust Mephit.md"),
        ("Dust", "Places/Dust.md"),
    ]));
    LINKS.with(|kept| *kept.borrow_mut() = links.clone());
    let pair = show(&mut shell, "");
    let words = |pair: &Pair| pair.note_words.borrow().clone();
    let rows = |shell: &mut Shell, pair: &Pair| {
        let note = pair.note.clone();
        shell.update(move |_, _, cx| note.link_rows(cx))
    };
    pair.reset(&mut shell, Which::Note, "Met ", 4..4, false);
    shell.type_text("[[bra");
    assert_eq!(
        rows(&mut shell, &pair),
        Some(4),
        "two notes of one name are two rows, then both Create actions"
    );
    let names = crate::gui::kit::probe::names();
    let bran = |folder: &str| {
        names
            .iter()
            .any(|name| name.starts_with("Bran · ") && name.ends_with(folder))
    };
    assert!(
        bran("NPCs") && bran("Places"),
        "each row says its folder: {names:?}"
    );
    shell.capture("note-editor-link-picker__01-two-of-one-name__1200x800");
    // Typing does not choose between equally good names, even for a partial name.
    shell.press("enter");
    assert_eq!(words(&pair), "Met [[bra");
    shell.expect_unclipped("Create by type…");
    shell.press("down down enter");
    assert_eq!(words(&pair), "Met [[Places/Bran|Bran]]");
    assert_eq!(rows(&mut shell, &pair), None, "the pick closed the picker");
    shell.type_text(" today");
    assert_eq!(
        words(&pair),
        "Met [[Places/Bran|Bran]] today",
        "the note goes on"
    );
    shell.press("ctrl-z ctrl-z");
    assert_eq!(
        words(&pair),
        "Met [[bra",
        "one Ctrl+Z took the link back whole"
    );
    // Escape leaves the words as typed; so does a new line.
    pair.reset(&mut shell, Which::Note, "Met ", 4..4, false);
    shell.type_text("[[ci");
    assert_eq!(rows(&mut shell, &pair), Some(3));
    shell.press("escape");
    assert_eq!(rows(&mut shell, &pair), None, "Escape closed it");
    assert_eq!(words(&pair), "Met [[ci", "Escape left the words");
    pair.reset_note_at(&mut shell, "Met [[ci before dawn.", 8);
    shell.type_text("nder");
    shell.press("ctrl-k enter");
    assert_eq!(
        words(&pair),
        "Met [[Creatures/Cinder Wolf|Cinder Wolf]] before dawn.",
        "resuming stops at the caret and keeps the following prose"
    );
    // The picker holds what was typed, by both ends: `[[` before words, then End, closes it,
    // and nothing after the caret becomes its words.
    pair.reset(&mut shell, Which::Note, "Bran owes rent", 0..0, false);
    shell.type_text("[[");
    assert!(rows(&mut shell, &pair).is_some(), "the picker opens");
    shell.press("end");
    assert_eq!(
        rows(&mut shell, &pair),
        None,
        "a caret moved away closes it"
    );
    assert_eq!(words(&pair), "[[Bran owes rent");
    // No picker where a link cannot go: code, a comment. In a table its bar is `\|`.
    for (note, at) in [("```\nx\n```", 4), ("Seen %% hidden", 14)] {
        pair.reset(&mut shell, Which::Note, note, at..at, false);
        shell.type_text("[[");
        assert_eq!(rows(&mut shell, &pair), None, "no picker in {note:?}");
    }
    pair.reset(
        &mut shell,
        Which::Note,
        "| A | B |\n|---|---|\n| x |  |",
        26..26,
        false,
    );
    shell.type_text("[[cinder");
    shell.press("enter");
    assert_eq!(
        words(&pair),
        "| A | B |\n|---|---|\n| x | [[Creatures/Cinder Wolf\\|Cinder Wolf]] |",
        "a table's link writes its bar as \\|"
    );
    // A heading and label belong to the link, never to its filename.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Dust#Road|the trail");
    shell.press("enter");
    assert_eq!(words(&pair), "[[Places/Dust#Road|the trail]]");
    shell.press("left left ctrl-k");
    shell.expect_unclipped("Choose existing");
    shell.press("ctrl-a");
    shell.type_text("Cinder Wolf");
    shell.press("enter");
    assert_eq!(words(&pair), "[[Creatures/Cinder Wolf#Road|the trail]]");
    shell.press("ctrl-z");
    assert_eq!(words(&pair), "[[Places/Dust#Road|the trail]]");
    // Complete a heading or block from this draft even if it has never been saved.
    for (query, link) in [
        ("[[#lan|there", "[[#Lantern ford|there]]"),
        ("[[#^mar", "[[#^mark-1]]"),
    ] {
        let body = "## Lantern ford\n\nBring a lamp. ^mark-1\n\nSee ";
        pair.reset(&mut shell, Which::Note, body, body.len()..body.len(), false);
        shell.type_text(query);
        shell.press("enter");
        assert_eq!(words(&pair), format!("{body}{link}"));
    }
    // Tab under `[[` is the note's own: the picker does not take it, and the words stay as typed.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Ash");
    shell.press("tab");
    assert_eq!(words(&pair), "[[Ash", "Tab under [[ keeps the typed words");
    // Create: no note has the words; Enter makes one and links it.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Ash Tower");
    assert_eq!(rows(&mut shell, &pair), Some(2), "both Create actions");
    shell.press("enter");
    assert_eq!(words(&pair), "[[Ash Tower]]");
    assert_eq!(links.created.borrow().as_slice(), ["Ash Tower"]);
    // Its Undo, under the note: the inverse of its one edit. The note goes, and the words the
    // link replaced (the marks and the words typed) come back in its place.
    let says =
        |shell: &mut Shell, part: &str| shell.texts().iter().any(|(words, _)| words.contains(part));
    assert!(says(
        &mut shell,
        "Added “Ash Tower” to the World and linked it."
    ));
    shell.capture("note-editor-link-picker__02-made-note__1200x800");
    shell.click("Undo add “Ash Tower”");
    assert_eq!(words(&pair), "[[Ash Tower", "Undo put the typed words back");
    assert!(links.created.borrow().is_empty(), "Undo removed the note");
    shell.expect_no_target("Undo add “Ash Tower”", "its line went with its Undo");
    let no_history = |shell: &mut Shell, expected: &str| {
        shell.update(|_, window, cx| pair.note.focus(window, cx));
        shell.press("ctrl-z");
        assert_eq!(words(&pair), expected, "Ctrl+Z cannot link a removed file");
        shell.press("ctrl-shift-z");
        assert_eq!(words(&pair), expected, "Redo cannot link a removed file");
        assert_eq!(pair.draft.borrow().versions.steps(), (0, 0));
    };
    no_history(&mut shell, "[[Ash Tower");
    // A second view changes both ends before this editor sees either edit.
    pair.reset_note_at(&mut shell, "At dawn ", 8);
    shell.type_text("[[Ash Tower");
    shell.press("enter");
    let now = pair.write(|draft| {
        let TestDraft { words, versions } = draft;
        versions.own(words, "By dusk [[Ash Tower]]", None);
        versions.own(words, "By dusk [[Ash Tower]] fell.", None);
    });
    shell.update(|_, window, cx| pair.note.follow(&now, window, cx));
    shell.click("Undo add “Ash Tower”");
    assert_eq!(
        words(&pair),
        "By dusk [[Ash Tower fell.",
        "Undo follows the link through every edit from the other view"
    );
    // The file appears between planning and creating it. No Redo of that failed link, and
    // the earlier typing stays undoable.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Ash Tower");
    let typed = pair.draft.borrow().versions.steps();
    assert!(typed.0 > 0);
    links.created.borrow_mut().push("Ash Tower".to_owned());
    shell.press("enter");
    assert!(says(&mut shell, "The file appeared before Create."));
    shell.press("escape ctrl-shift-z");
    assert_eq!(
        words(&pair),
        "[[Ash Tower",
        "a failed create leaves no Redo"
    );
    assert_eq!(pair.draft.borrow().versions.steps(), typed);
    // A failed Create also leaves an earlier Redo available.
    pair.reset(&mut shell, Which::Note, "Ash Tower", 9..9, false);
    shell.type_text("s");
    shell.press("ctrl-z ctrl-a ctrl-k");
    assert_eq!(words(&pair), "Ash Tower");
    assert_eq!(pair.draft.borrow().versions.steps(), (0, 1));
    shell.press("enter");
    assert!(says(&mut shell, "The file appeared before Create."));
    shell.type_text("s");
    assert!(says(&mut shell, "The file appeared before Create."));
    shell.press("escape ctrl-shift-z");
    assert_eq!(words(&pair), "Ash Towers", "Redo still owns the suffix");
    links.created.borrow_mut().clear();
    // Ctrl+K over selected words, then Create: Undo gives the selected words back whole.
    pair.reset(&mut shell, Which::Note, "Met Ash Tower today", 4..13, false);
    shell.press("ctrl-k");
    assert_eq!(rows(&mut shell, &pair), Some(2), "both Create actions");
    // Tab and Shift+Tab stay inside the picker (its focus trap): it stays open, and as many of
    // each give the search field the keyboard back, so Enter still chooses.
    shell.press("tab tab tab");
    assert_eq!(rows(&mut shell, &pair), Some(2), "Tab keeps the picker");
    shell.press("shift-tab shift-tab shift-tab");
    assert_eq!(rows(&mut shell, &pair), Some(2), "Shift+Tab keeps it");
    shell.press("enter");
    assert_eq!(words(&pair), "Met [[Ash Tower]] today");
    shell.click("Undo add “Ash Tower”");
    assert_eq!(
        words(&pair),
        "Met Ash Tower today",
        "a typed-over selection comes back whole"
    );
    // The same link typed again before it: Undo takes back its own edit, never the other link.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Ash Tower");
    shell.press("enter home");
    shell.insert_text("[[Ash Tower]] ");
    assert_eq!(words(&pair), "[[Ash Tower]] [[Ash Tower]]");
    shell.click("Undo add “Ash Tower”");
    assert_eq!(
        words(&pair),
        "[[Ash Tower]] [[Ash Tower",
        "Undo took back its own link, not the one typed later"
    );
    assert!(links.created.borrow().is_empty());
    // A, then an unrelated B: Undo of A leaves B's note, B's link and the words between.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Ash Tower");
    shell.press("enter");
    shell.type_text(" and ");
    shell.type_text("[[Brook Mill");
    shell.press("enter");
    assert_eq!(words(&pair), "[[Ash Tower]] and [[Brook Mill]]");
    shell.click("Earlier additions (1)");
    shell.click("Undo add “Ash Tower”");
    assert_eq!(
        words(&pair),
        "[[Ash Tower and [[Brook Mill]]",
        "B's words stay"
    );
    assert_eq!(
        links.created.borrow().as_slice(),
        ["Brook Mill"],
        "B's note stays"
    );
    // B's file changed since: its Undo refuses, says why, and changes nothing.
    links.created.borrow_mut().clear();
    shell.click("Undo add “Brook Mill”");
    assert_eq!(
        words(&pair),
        "[[Ash Tower and [[Brook Mill]]",
        "a refused Undo changes no word"
    );
    assert!(says(
        &mut shell,
        "“Brook Mill” changed or moved since Splat made it"
    ));
    shell.expect_no_target("Undo add “Brook Mill”", "a refused Undo ends");
    // The words changed where the link was (an outside change): the Undo refuses, says why,
    // and the note stays.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[Cold Ford");
    shell.press("enter");
    let undo = shell.scroll_into_view("Undo add “Cold Ford”");
    shell.mouse(
        crate::gui::harness::MouseInput::Down,
        undo,
        gpui::Modifiers::default(),
    );
    pair.loaded_words(&mut shell, "Cold");
    shell.expect_no_target("Undo add “Cold Ford”", "a change ends Undo before release");
    shell.mouse(
        crate::gui::harness::MouseInput::Up,
        undo,
        gpui::Modifiers::default(),
    );
    assert_eq!(words(&pair), "Cold");
    assert_eq!(
        links.created.borrow().as_slice(),
        ["Cold Ford"],
        "a link that changed stops the Undo before it acts"
    );
    assert!(says(
        &mut shell,
        "The link to “Cold Ford” changed since Splat wrote it"
    ));
    shell.capture("note-editor-link-picker__03-made-note-ended__1200x800");
    // A pasted image: saved for the note and embedded over the selected words, one step, with
    // its result line and its Undo, which puts the words back and removes the file.
    let clip = |shell: &mut Shell, format: gpui::ImageFormat| {
        let bytes: &[u8] = match format {
            gpui::ImageFormat::Gif => b"GIF89a image",
            _ => b"\x89PNG\r\n\x1a\n image",
        };
        let image = gpui::Image::from_bytes(format, bytes.to_vec());
        shell.update(move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        });
    };
    links.created.borrow_mut().clear();
    let hidden = "M%%secret%%ara";
    pair.reset(&mut shell, Which::Note, hidden, 0..hidden.len(), false);
    clip(&mut shell, gpui::ImageFormat::Png);
    shell.press("ctrl-v");
    assert_eq!(
        words(&pair),
        hidden,
        "image paste must keep hidden comments"
    );
    assert!(links.created.borrow().is_empty(), "no image was saved");
    pair.reset(&mut shell, Which::Note, "Map: here", 5..9, false);
    clip(&mut shell, gpui::ImageFormat::Png);
    shell.press("ctrl-shift-v");
    assert_eq!(words(&pair), "Map: here", "Ctrl+Shift+V pastes words only");
    shell.press("ctrl-v");
    assert_eq!(words(&pair), "Map: ![[Pasted image.png]]");
    assert!(says(
        &mut shell,
        "Saved “Pasted image.png” in Art and embedded it."
    ));
    shell.capture("note-editor-link-picker__04-pasted-image__1200x800");
    shell.click("Undo add “Pasted image.png”");
    assert_eq!(
        words(&pair),
        "Map: here",
        "Undo put the selected words back"
    );
    assert!(links.created.borrow().is_empty(), "Undo removed the image");
    no_history(&mut shell, "Map: here");
    // A list of local image URIs is one paste, even with escaped names and CRLF.
    let temp = tempfile::tempdir().unwrap();
    let paths = ["Cold Ford.png", "Mill.png"].map(|name| temp.path().join(name));
    let uris = paths.each_ref().map(|path| {
        std::fs::write(path, b"\x89PNG\r\n\x1a\nimage").unwrap();
        url::Url::from_file_path(path).unwrap().to_string()
    });
    for item in [
        gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(paths.into())).into(),
        gpui::ClipboardItem::new_string_with_metadata(
            format!("{}\r\n", uris.join("\r\n")),
            "<b>Other format</b>".into(),
        ),
    ] {
        pair.reset(&mut shell, Which::Note, "Map: here", 5..9, false);
        shell.update(move |_, _, cx| cx.write_to_clipboard(item));
        shell.press("ctrl-v");
        assert_eq!(words(&pair), "Map: ![[Cold Ford.png]]\n![[Mill.png]]");
        shell.press("ctrl-z");
        assert_eq!(words(&pair), "Map: here");
        assert!(says(&mut shell, "“Mill.png” stays in Art."));
        shell.expect_unclipped("Show files");
        shell.press("ctrl-shift-z");
        assert_eq!(words(&pair), "Map: ![[Cold Ford.png]]\n![[Mill.png]]");
        shell.expect_unclipped("Show files");
        shell.expect_no_target("Undo add “Mill.png”", "text Undo already removed the embed");
        assert_eq!(
            links.created.borrow().as_slice(),
            ["Cold Ford.png", "Mill.png"]
        );
        links.created.borrow_mut().clear();
    }
    for (text, key) in [
        (uris[0].clone(), "ctrl-shift-v"),
        (format!("{}\nKeep this", uris[0]), "ctrl-v"),
        ("file://elsewhere/Map.png".to_owned(), "ctrl-v"),
    ] {
        pair.reset(&mut shell, Which::Note, "", 0..0, false);
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()))
        });
        shell.press(key);
        assert_eq!(words(&pair), text);
    }
    assert!(links.created.borrow().is_empty());
    // A kind Splat does not show: nothing goes in, and the line under the note says why.
    pair.reset(&mut shell, Which::Note, "Map: here", 9..9, false);
    clip(&mut shell, gpui::ImageFormat::Gif);
    shell.press("ctrl-v");
    assert_eq!(words(&pair), "Map: here");
    assert!(says(
        &mut shell,
        "This is a GIF image, so nothing was added."
    ));
    // Three files dropped: one edit, each on a line of its own, each with its own Undo. Undo of
    // A leaves B's and C's files and embeds; then Undo of C leaves B's.
    pair.reset(&mut shell, Which::Note, "Seen", 4..4, false);
    let note = shell.bounds("Note editor").expect("the note").center();
    shell.drop_files(
        note,
        &[
            "/elsewhere/Ford.png",
            "/elsewhere/Mill.png",
            "/elsewhere/Weir.png",
        ],
    );
    assert_eq!(
        words(&pair),
        "Seen![[Ford.png]]\n![[Mill.png]]\n![[Weir.png]]"
    );
    assert!(
        !says(&mut shell, "so nothing was added"),
        "a new paste or drop ends the line that said why the last went in as nothing"
    );
    // Text Undo kept the earlier files and ended their actions. The next
    // addition clears those notices.
    shell.click("Earlier additions (2)");
    shell.scroll_into_view("Undo add “Ford.png”");
    shell.click("Undo add “Ford.png”");
    assert_eq!(
        words(&pair),
        "Seen\n![[Mill.png]]\n![[Weir.png]]",
        "B's and C's embeds stay"
    );
    assert_eq!(
        links.created.borrow().as_slice(),
        ["Mill.png", "Weir.png"],
        "B's and C's files stay"
    );
    shell.click("Undo add “Weir.png”");
    assert_eq!(words(&pair), "Seen\n![[Mill.png]]", "B's embed stays");
    assert_eq!(links.created.borrow().as_slice(), ["Mill.png"]);
    shell.click("Undo add “Mill.png”");
    assert_eq!(words(&pair), "Seen");
    // In a callout each embed's line keeps the quote mark; the drop is one step of Ctrl+Z.
    pair.reset(
        &mut shell,
        Which::Note,
        "> [!note] Seen\n> Here",
        21..21,
        false,
    );
    shell.drop_files(note, &["/elsewhere/Ford.png", "/elsewhere/Mill.png"]);
    assert_eq!(
        words(&pair),
        "> [!note] Seen\n> Here![[Ford.png]]\n> ![[Mill.png]]",
        "the second embed stays in the callout"
    );
    shell.press("ctrl-z");
    assert_eq!(
        words(&pair),
        "> [!note] Seen\n> Here",
        "one Ctrl+Z takes the drop back"
    );
    links.created.borrow_mut().clear();
    // A watched paragraph is off screen with a reversed selection. Files follow
    // the visible drop caret. Undo restores the original selection as well.
    let long = format!(
        "Keep these words.\n\n{}Map of the ford.",
        "A quiet night.\n\n".repeat(30)
    );
    pair.reset(&mut shell, Which::Note, &long, 0..4, true);
    let scroll = shell.inspect(|cx| pair.note.scroll(cx));
    scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y));
    shell.settle();
    let target = long.find("ford.").unwrap();
    let mut point = shell.inspect(|cx| {
        assert!(
            pair.note
                .caret_bounds(cx)
                .is_none_or(|b| b.bottom() < scroll.bounds().top())
        );
        pair.note
            .drawn_point(target, cx)
            .expect("a word in the last paragraph")
    });
    point.y += Type::Prose.line_px() / 2.;
    assert!(scroll.bounds().contains(&point));
    let before = shell.screenshot();
    shell.hold_files(point, &["/elsewhere/Oak.png"]);
    assert_eq!(
        pair.note_selection(&mut shell),
        0..4,
        "hover leaves the selection alone"
    );
    let showing = shell.screenshot();
    let x = f32::from(point.x).round() as u32;
    let y = f32::from(point.y) as u32;
    assert_ne!(
        before.get_pixel(x, y),
        showing.get_pixel(x, y),
        "the drop caret is drawn"
    );
    shell.release_files(point);
    assert_eq!(words(&pair), long.replace("ford.", "![[Oak.png]]ford."));
    shell.press("ctrl-z");
    assert_eq!(pair.state(&mut shell, Which::Note), (long, 0..4, true));
    links.created.borrow_mut().clear();
    pair.reset(&mut shell, Which::Note, "Seen", 4..4, false);
    // Files held over the note and taken out of the window again: the hold ends with the
    // drag, so the ring goes and no later drag drops them; nothing went in.
    let held = |shell: &mut Shell, pair: &Pair| shell.inspect(|cx| pair.note.holds_drop(cx));
    shell.hold_files(note, &["/elsewhere/Gate.png"]);
    assert!(held(&mut shell, &pair), "files held over the note are held");
    shell.files_leave();
    assert!(!held(&mut shell, &pair), "the hold ends with the drag");
    assert_eq!(words(&pair), "Seen");
    // `NoteHandle::insert_link`: over the selected words, which it shows, as one step.
    pair.reset(&mut shell, Which::Note, "Met wolf today", 4..8, false);
    let (note, wolf) = (
        pair.note.clone(),
        super::NoteKey::File {
            id: uuid::Uuid::from_u128(3),
            path: "Creatures/Cinder Wolf.md".into(),
        },
    );
    let inserted = shell.update(move |_, window, cx| note.insert_link(&wolf, window, cx));
    assert_eq!(inserted, Ok(()));
    assert_eq!(words(&pair), "Met [[Creatures/Cinder Wolf|wolf]] today");
    shell.press("ctrl-z");
    assert_eq!(words(&pair), "Met wolf today", "one Ctrl+Z takes it back");
    // `/` where a word starts lists the commands; `Link a note` turns it into `[[`.
    pair.reset(&mut shell, Which::Note, "Met ", 4..4, false);
    shell.type_text("and/");
    assert_eq!(
        rows(&mut shell, &pair),
        None,
        "a slash in a word is a slash"
    );
    shell.type_text(" /");
    assert_eq!(rows(&mut shell, &pair), Some(8), "all inline commands");
    shell.type_text("lin");
    assert_eq!(rows(&mut shell, &pair), Some(1), "the letters narrow them");
    shell.press("enter");
    assert_eq!(words(&pair), "Met and/ [[");
    shell.type_text("wolf");
    shell.press("enter");
    assert_eq!(
        words(&pair),
        "Met and/ [[Creatures/Cinder Wolf|Cinder Wolf]]"
    );
    shell.type_text(" /");
    shell.press("up down enter");
    assert!(
        words(&pair).ends_with(" [["),
        "Down wraps from the last command to Link a note"
    );
    // Ctrl+K on selected words: the link shows them exactly; white space stays outside it.
    pair.reset(&mut shell, Which::Note, "We saw the wolf .", 10..16, false);
    shell.press("ctrl-k");
    assert!(
        !shell.read(|root| root.app.lookup.open),
        "Ctrl+K on a selection is the note's"
    );
    assert_eq!(
        rows(&mut shell, &pair),
        Some(3),
        "Cinder Wolf and both Create actions"
    );
    // The first pick is queued until the end of the event. A replacement
    // picker can hold the very same selection, revision and search words.
    shell.update(|_, window, cx| {
        pair.note.link_press_active(window, cx);
        assert!(pair.note.pick_link(window, cx));
    });
    shell.settle();
    assert_eq!(
        words(&pair),
        "We saw the wolf .",
        "the earlier pick expired"
    );
    assert_eq!(
        rows(&mut shell, &pair),
        Some(3),
        "the new picker stays open"
    );
    shell.press("enter");
    assert_eq!(words(&pair), "We saw the [[Creatures/Cinder Wolf|wolf]] .");
    // The two sources can return a partial match before the exact name.
    pair.reset(&mut shell, Which::Note, "", 0..0, false);
    shell.type_text("[[dust");
    shell.press("enter");
    assert_eq!(words(&pair), "[[Places/Dust|Dust]]", "an exact name wins");
    pair.reset(&mut shell, Which::Note, "At dusk", 3..7, false);
    shell.press("ctrl-k enter");
    assert_eq!(words(&pair), "At dusk", "a loose suggestion needs a choice");
    assert_eq!(
        rows(&mut shell, &pair),
        Some(4),
        "two Create actions and both suggestions"
    );
    // With no row selected, Down reaches the first suggestion.
    shell.press("down enter");
    assert_eq!(words(&pair), "At [[Creatures/Dust Mephit|dusk]]");
    // The search words and the shown words are two values: the DM searches `bran` for `the
    // smith`; the words shown keep every letter.
    pair.reset(&mut shell, Which::Note, "Paid a [b]|c today.", 5..12, false);
    shell.press("ctrl-k");
    shell.expect_bounds("Find a note", "the picker's own search field");
    shell.press("ctrl-a");
    shell.type_text("bran");
    assert_eq!(
        rows(&mut shell, &pair),
        Some(4),
        "two Brans and both Create actions"
    );
    shell.press("enter");
    assert_eq!(
        words(&pair),
        "Paid a [b]|c today.",
        "a duplicate name needs a choice"
    );
    shell.press("down down enter");
    assert_eq!(words(&pair), "Paid [[Places/Bran|a [b]|c]] today.");
    // Over part of a link, the link is taken whole and keeps the words it shows.
    pair.reset(
        &mut shell,
        Which::Note,
        "See [[Creatures/Cinder Wolf|wolf]] now",
        30..32,
        false,
    );
    shell.press("ctrl-k ctrl-a");
    shell.type_text("bran");
    shell.press("down enter");
    assert_eq!(words(&pair), "See [[NPCs/Bran|wolf]] now");
    // A partial label also takes a Markdown link whole. Opening and
    // dismissing the picker keeps the original URL and selection.
    let web = "See [wolf](https://example.org/wolf) now";
    pair.reset(&mut shell, Which::Note, web, 6..8, false);
    shell.press("shift-f10");
    shell.click("Link");
    shell.expect_unclipped("Find a note");
    assert_eq!(words(&pair), web);
    shell.press("escape");
    assert_eq!(words(&pair), web);
    assert_eq!(pair.note_selection(&mut shell), 6..8);
    shell.press("ctrl-k enter");
    assert_eq!(words(&pair), "See [[Creatures/Cinder Wolf|wolf]] now");
    shell.press("ctrl-z");
    assert_eq!(words(&pair), web);
    // A long selection on one line opens the picker too, not Lookup.
    let long = "The harbour master owes the guild a great deal of silver this winter.";
    pair.reset(&mut shell, Which::Note, long, 0..long.len(), false);
    shell.press("ctrl-k");
    assert!(
        shell.bounds("Find a note").is_some() && !shell.read(|root| root.app.lookup.open),
        "a long selection opens the picker"
    );
    // Escape in the picker's own field closes it and gives the note the keyboard back.
    shell.press("escape");
    assert_eq!(
        rows(&mut shell, &pair),
        None,
        "Escape in the field closes it"
    );
    assert_eq!(words(&pair), long, "and changes no word");
    let across = "At dusk\nby the ford";
    pair.reset(&mut shell, Which::Note, across, 0..across.len(), false);
    shell.press("ctrl-k");
    assert!(!shell.lookup_open());
    assert!(says(
        &mut shell,
        "Select words on one line that can take a link."
    ));
    assert_eq!(pair.note_selection(&mut shell), 0..across.len());
    // Cost: a key asks the source for the rows in view only, at any size.
    let mut asked = Vec::new();
    for count in [5_000, 20_000] {
        let notes: Vec<(String, String)> = (0..count)
            .map(|at| (format!("Name {at}"), format!("Notes/Name {at}.md")))
            .collect();
        let notes: Vec<(&str, &str)> = notes
            .iter()
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        LINKS.with(|kept| *kept.borrow_mut() = Rc::new(TestLinks::of(&notes)));
        let pair = show(&mut shell, "");
        pair.reset(&mut shell, Which::Note, "", 0..0, false);
        shell.type_text("[[nam");
        super::ROWS_ASKED.with(|rows| rows.set(0));
        shell.type_text("e");
        shell.press("down");
        shell.settle();
        asked.push(super::ROWS_ASKED.with(Cell::get));
        let footer = format!(
            "The best {} of {count}. Type more words to narrow them.",
            super::BEST
        );
        assert!(
            shell.texts().iter().any(|(words, _)| *words == footer),
            "the list says it shows the best of {count}"
        );
        shell.press("escape enter");
        shell.type_text("/");
        assert!(
            shell.shows_text("3 × 3 · Set size with /4x3") && !shell.shows_text(&footer),
            "the slash menu fits all nine commands without the prior search count"
        );
    }
    assert!(asked[0] > 0, "the rows in view were asked: {asked:?}");
    assert_eq!(
        asked[0], asked[1],
        "a key asks for the same rows at 5,000 notes and at 20,000"
    );
    LINKS.with(|kept| *kept.borrow_mut() = Rc::new(TestLinks::of(&[])));
}

#[test]
fn table_cells_in_a_note() {
    let mut shell = Shell::new("table-cells", Seed::Empty);
    let pair = show(&mut shell, "Before\n\n\n\nAfter");
    let original = "Before\n\n\n\nAfter";
    pair.reset_note_at(&mut shell, original, 8);
    shell.type_text("/");
    shell.type_text("4x");
    assert!(shell.shows_text("Type the number of columns."));
    assert!(!shell.shows_text("Insert table"));
    shell.type_text("3");
    assert!(shell.shows_text("First row is the header"));
    assert!(shell.shows_text("4 rows × 3 columns"));
    shell.capture("note-table__01-size__1200x800");
    shell.press("enter");
    let blank =
        "Before\n\n|  |  |  |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |\n|  |  |  |\n\nAfter";
    assert_eq!(
        pair.note_words.borrow().as_str(),
        blank,
        "size creates a table"
    );
    shell.press("ctrl-z");
    assert_eq!(pair.note_words.borrow().as_str(), "Before\n\n/4x3\n\nAfter");
    shell.press("ctrl-shift-z");
    shell.type_text("Watch");
    shell.press("tab");
    shell.type_text("Post");
    shell.press("enter");
    shell.type_text("A|B");
    assert!(
        pair.note_words
            .borrow()
            .contains("| Watch | Post |  |\n| --- | --- | --- |\n|  | A\\|B |  |"),
        "edit only the target cell: {}",
        pair.note_words.borrow()
    );

    shell.capture("note-table__02-cell__1200x800");
    shell.press("ctrl-alt-down");
    shell.type_text("Third");
    assert!(pair.note_words.borrow().contains("| Third |  |  |"));
    shell.press("ctrl-z ctrl-z");
    assert!(!pair.note_words.borrow().contains("Third"));
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert!(pair.note_words.borrow().contains("| Third |  |  |"));

    pair.reset_note_at(&mut shell, original, 8);
    shell.type_text("/i");
    shell.press("up enter");
    assert!(
        pair.note_words.borrow().contains("| --- | --- | --- |"),
        "Up wraps from Image to Insert table in the filtered commands"
    );

    let uneven = "Before\n\n| Post | Watch |\n| --- | --- |\n| East |";
    pair.reset_note_at(&mut shell, uneven, 0);
    let post = shell
        .text_bounds(|text| text == "Post")
        .expect("table heading");
    shell.click_at(post.center());
    shell.press("ctrl-alt-up");
    assert!(
        shell.shows_text("The header must stay first."),
        "{:?}",
        shell.texts()
    );
    shell.press("ctrl-alt-right");
    assert!(
        shell.shows_text("Edit uneven rows as source."),
        "{:?}",
        shell.texts()
    );
    let short = "| Post | Watch |\n| --- | --- |\n| East | Late |";
    pair.reset_note_at(&mut shell, short, 0);
    shell.press("ctrl-end enter");
    assert!(shell.shows_text("Ctrl+Alt+Down adds a row."));
    assert_eq!(pair.note_words.borrow().as_str(), short);
    shell.press("ctrl-alt-down");
    assert!(!shell.shows_text("Ctrl+Alt+Down adds a row."));
    assert!(pair.note_words.borrow().ends_with("|  |  |"));
}

#[test]
fn table_cells_in_a_note_with_the_mouse() {
    for width in [960, 1200] {
        let mut shell = Shell::sized(
            &format!("table-mouse-{width}"),
            Seed::Empty,
            width as f32,
            800.,
        );
        let words = "Tonight\n\n| Watch | Post | Signal |\n| :--- | --- | ---: |\n| First | North gate | Bell |\n| Second | East gate | Torch |\n\nAt dawn";
        let pair = show(&mut shell, words);
        let at = |shell: &mut Shell, word: &str| {
            shell
                .text_bounds(|s| s == word)
                .unwrap_or_else(|| panic!("expected {word} in the rendered table"))
                .center()
        };
        let after = at(&mut shell, "At dawn");
        let first = at(&mut shell, "First");
        let gate = at(&mut shell, "North gate");
        let heading = at(&mut shell, "Watch");
        let hover = |shell: &mut Shell, point| {
            shell.pointer_batch(vec![pointer::hover(point)]);
        };
        hover(&mut shell, heading);
        shell.capture(&format!("note-table__03-hover__{width}x800"));
        let active = |shell: &mut Shell| {
            shell.inspect(|cx| {
                pair.note
                    .model(cx, |model| model.active_cell().map(|c| (c.row, c.column)))
            })
        };
        shell.click_at(first);
        assert_eq!(active(&mut shell), Some((1, 0)), "click opens one cell");
        assert_eq!(at(&mut shell, "At dawn"), after);
        shell.click_at(gate);
        assert_eq!(
            active(&mut shell),
            Some((1, 1)),
            "a second cell on the same row"
        );
        assert_eq!(pair.note_words.borrow().as_str(), words);
        shell.press("home right shift-home");
        assert_eq!(
            pair.note_text(&mut shell),
            words,
            "Home keeps the table intact"
        );
        assert_eq!(active(&mut shell), Some((1, 1)));
        assert_eq!(&words[pair.note_selection(&mut shell)], "N");
        // The same bytes stay selected when the input grows to the whole
        // table and when the editor goes back to this one cell.
        let selected = pair.state(&mut shell, Which::Note);
        for cell in [None, Some((1, 1))] {
            shell.press("ctrl-e");
            assert_eq!(active(&mut shell), cell);
            assert_eq!(pair.state(&mut shell, Which::Note), selected);
        }
        shell.press("end shift-left shift-left shift-left shift-left ctrl-b");
        let bold = words.replace("North gate", "North **gate**");
        assert_eq!(
            pair.note_text(&mut shell),
            bold,
            "Bold styles only the selected word of this cell"
        );
        assert_eq!(active(&mut shell), Some((1, 1)));
        shell.press("shift-f10");
        shell.expect_unclipped("Bold (checked)");
        shell.click("Italic");
        let both = words.replace("North gate", "North ***gate***");
        assert_eq!(pair.note_text(&mut shell), both, "the menu adds italic");
        shell.press("ctrl-i ctrl-b");
        assert_eq!(pair.note_text(&mut shell), words, "both keys toggle off");
        shell.press("ctrl-z ctrl-z");
        assert_eq!(pair.note_text(&mut shell), both, "Undo restores both marks");
        shell.press("tab");
        assert_eq!(active(&mut shell), Some((1, 2)));
        shell.capture(&format!("note-table__06-styled__{width}x800"));
        shell.press("ctrl-z ctrl-z");
        assert_eq!(pair.note_text(&mut shell), words);
        for (action, removed) in [("Delete row", "First"), ("Delete column", "Post")] {
            shell.click_at(gate);
            shell.press("shift-f10");
            shell.expect_unclipped(action);
            shell.click(action);
            let now = pair.note_text(&mut shell);
            assert!(!now.contains(removed) && !now.contains("North gate"));
            assert!(now.contains("Torch"), "unrelated cells stay");
            shell.press("ctrl-z");
            assert_eq!(
                pair.note_text(&mut shell),
                words,
                "Undo {action} restores exact bytes"
            );
        }
        shell.click_at(gate);
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("North\nRoad".into()))
        });
        shell.press("end ctrl-v");
        assert!(shell.shows_text("A cell holds one line."));
        assert_eq!(pair.note_text(&mut shell), words, "wait for a choice");
        shell.expect_unclipped("Edit table as source");
        shell.click("Paste as one line");
        assert_eq!(
            pair.note_text(&mut shell),
            words.replace("North gate", "North gateNorth Road")
        );
        shell.press("ctrl-z");
        assert_eq!(pair.note_text(&mut shell), words);
        shell.click_at(gate);
        shell.press("shift-f10");
        shell.expect_bounds("Insert column left", "the cell menu");
        shell.capture(&format!("note-table__04-menu__{width}x800"));
        shell.click("Insert column left");
        assert_eq!(active(&mut shell), Some((0, 1)));
        assert!(
            pair.note_words
                .borrow()
                .contains("| First |  | North gate | Bell |")
        );
        shell.press("ctrl-z");
        assert_eq!(pair.note_words.borrow().as_str(), words);
        hover(&mut shell, heading);
        shell.click("Insert row below row 1");
        assert!(
            pair.note_words
                .borrow()
                .contains("| :--- | --- | ---: |\n|  |  |  |\n| First")
        );
        shell.click("Add row");
        assert_eq!(active(&mut shell), Some((4, 0)));
        shell.click("Add column");
        assert_eq!(active(&mut shell), Some((0, 3)));
        hover(&mut shell, heading);
        shell.click("Insert column to the right of column 1");
        assert_eq!(active(&mut shell), Some((0, 1)));
        shell.press("shift-f10");
        shell.click("Edit table as source");
        assert_eq!(active(&mut shell), None);

        // A table in Source has no projection. Edit label must open the cell
        // before typing, so the link keeps its destination and the pipe is escaped.
        let table = "| Country |\n| --- |\n| [[Verori]] |";
        pair.reset_note_at(&mut shell, table, table.find("Verori").unwrap() + 2);
        assert_eq!(active(&mut shell), None);
        shell.press("shift-f10");
        shell.click("Edit label");
        assert_eq!(active(&mut shell), Some((1, 0)));
        shell.type_text("Home");
        assert_eq!(
            pair.note_text(&mut shell),
            table.replace("Verori", r"Verori\|Home")
        );
        shell.press("ctrl-z");
        assert_eq!(pair.note_text(&mut shell), table);

        // Pasting a copied alias over another link must not split the cell.
        let alias = "See [[East|Verori]]";
        let label = alias.find("Verori").unwrap();
        pair.reset(&mut shell, Which::Note, alias, label..label + 6, false);
        shell.press("ctrl-c");
        pair.reset_note_at(&mut shell, table, table.find("Verori").unwrap() + 2);
        shell.press("shift-f10");
        shell.click("Edit label");
        shell.press("ctrl-v");
        assert_eq!(
            pair.note_text(&mut shell),
            table.replace("Verori", r"East\|Verori")
        );
        assert_eq!(active(&mut shell), Some((1, 0)));
        shell.press("ctrl-z");
        assert_eq!(pair.note_text(&mut shell), table);

        // The fixed column and the scrolling columns must grow together when the
        // Markdown behind a short link wraps to several lines in the text area.
        let wide = format!(
            "Tonight\n\n| Post | {} |\n| --- | --- |\n| [Gate](https://example.org/long/destination/behind/a/short/label) | East |\n| Next | West |",
            "Destination".repeat(20)
        );
        pair.reset_note_at(&mut shell, &wide, 0);
        let gate = at(&mut shell, "Gate");
        shell.click_at(gate);
        shell.press("end");
        shell.capture(&format!("note-table__05-wide__{width}x800"));
        assert_eq!(active(&mut shell), Some((1, 0)));
        let caret = shell.inspect(|cx| pair.note.drawn_caret(cx).expect("link caret"));
        let next = shell.text_bounds(|s| s == "Next").expect("next row");
        let west = shell.text_bounds(|s| s == "West").expect("scrolling row");
        assert_eq!(next.top(), west.top(), "both halves of the row line up");
        assert!(caret.bottom() <= next.top(), "link fits above the next row");
        assert_eq!(pair.note_words.borrow().as_str(), wide);

        // The aliased link above the table triggers a second parse for
        // ambiguous pipes. It must not block an unrelated cell's style keys.
        let debts = "Ask [[Mara Vale|Mara]].\n\n## Debts\n\n| Name | Promise |\n| --- | --- |\n| Mara | Return the key |\n| Jon | Repair the sail |";
        pair.reset_note_at(&mut shell, debts, 0);
        let task = at(&mut shell, "Return the key");
        shell.click_at(task);
        let key = shell.inspect(|cx| {
            pair.note
                .input(cx)
                .read(cx)
                .range_to_bounds(&(12..12))
                .expect("inside key")
                .center()
        });
        shell.click_at_count(key, 1);
        shell.click_at_count(key, 2);
        assert_eq!(&debts[pair.note_selection(&mut shell)], "key");
        shell.press("ctrl-b ctrl-i");
        assert_eq!(
            pair.note_text(&mut shell),
            debts.replace("key", "***key***"),
            "a wiki alias elsewhere leaves the cell editable"
        );
        shell.press("ctrl-z ctrl-z");
        assert_eq!(pair.note_text(&mut shell), debts);
        shell.press("ctrl-home ctrl-end");
        assert_eq!(
            active(&mut shell),
            Some((2, 1)),
            "Ctrl+End enters the last cell"
        );
        shell.type_text("!");
        shell.press("ctrl-home ctrl-z");
        assert_eq!(
            active(&mut shell),
            Some((2, 1)),
            "Undo returns to the edited cell"
        );
        assert_eq!(pair.note_text(&mut shell), debts);
        let first = "| Name | Promise |\n| --- | --- |\n| Jon | Repair |\n\nAt dawn";
        pair.reset_note_at(&mut shell, first, first.len());
        shell.press("ctrl-home");
        assert_eq!(
            active(&mut shell),
            Some((0, 0)),
            "Ctrl+Home enters the first cell"
        );
        shell.press("ctrl-a");
        assert_eq!(pair.note_selection(&mut shell), 0..first.len());
    }
}

/// A link on its own line needs no adjacent word to enter the editor.
/// The same command on a selection is available with the mouse and keyboard.
#[test]
fn note_link_and_selection_menus() {
    for width in [960, 1920] {
        let mut shell = Shell::sized(
            &format!("note-actions-{width}"),
            Seed::World,
            width as f32,
            1080.,
        );
        shell.expect_index();
        let words = "[[Verori]]\n\nAt dusk";
        let pair = show(&mut shell, words);
        let right = |shell: &mut Shell, at| {
            shell.pointer_batch(pointer::click(at, Right, Default::default(), 1).into());
        };
        let hover = |shell: &mut Shell, at| {
            shell.pointer_batch(vec![pointer::hover(at)]);
            shell.wait(std::time::Duration::from_millis(800));
        };
        // The entire paragraph and its only link have the same accessible
        // name. Aim at the first word, away from the empty end of the line.
        let row = shell.expect_unclipped(Query::link("Verori"));
        let open = gpui::point(row.left() + px(6.), row.center().y);
        hover(&mut shell, open);
        shell.capture(&format!("note-actions__01-preview__{width}x1080"));
        assert!(
            shell.shows_text("Right-click for Edit label"),
            "{:?}",
            shell.texts()
        );
        right(&mut shell, open);
        assert!(shell.expect_unclipped("Edit label").top() >= row.bottom());
        shell.expect_unclipped("Follow link");
        for action in ["Change link", "Remove link", "Open beside"] {
            shell.expect_unclipped(action);
        }
        // A fresh hover while the menu is open must not start another preview.
        // This can also happen when the index first resolves a resting link.
        let builds = || crate::gui::kit::link_card::BUILDS.with(Cell::get);
        let before = builds();
        shell.pointer_batch(vec![pointer::hover(gpui::point(px(2.), px(2.)))]);
        hover(&mut shell, open);
        shell.expect_no_target("Link card", "the menu owns the space below the link");
        assert_eq!(builds(), before, "no preview behind a menu");
        shell.capture(&format!("note-actions__02-label__{width}x1080"));
        for action in ["Cut", "Copy", "Paste", "Paste as plain text", "Select all"] {
            shell.expect_unclipped(action);
        }
        shell.click("Edit label");
        assert!(!shell.lookup_open());
        assert_eq!(pair.note_selection(&mut shell), 2..8);
        shell.type_text("Home");
        assert_eq!(pair.note_text(&mut shell), "[[Verori|Home]]\n\nAt dusk");
        let line =
            |shell: &mut Shell, byte| shell.inspect(|cx| pair.note.bounds_at(byte, cx).unwrap());
        let home_line = line(&mut shell, 11);
        let home = home_line.center();
        hover(&mut shell, home);
        shell.capture(&format!("note-actions__03-active__{width}x1080"));
        let hint = shell
            .text_bounds(|text| text == "Click to edit. Ctrl+click or Ctrl+Enter to open.")
            .expect("the active link's hover hint");
        assert!(
            hint.top() >= home_line.bottom(),
            "the hint clears the link text"
        );
        assert!(
            hint.bottom() <= home_line.bottom() + home_line.size.height,
            "the hint fits in the blank line before the next paragraph"
        );
        right(&mut shell, home);
        hover(&mut shell, home);
        assert!(shell.expect_unclipped("Edit label").top() >= home_line.bottom());
        shell.expect_unclipped("Follow link");
        assert!(
            !shell.shows_text("Click to edit. Ctrl+click or Ctrl+Enter to open."),
            "the link hint must not cover the context menu"
        );
        shell.press("escape");
        shell.click_at(home);
        assert!(!shell.lookup_open());
        let caret = pair.note_selection(&mut shell);
        shell.press("ctrl-enter");
        assert!(shell.lookup_open());
        shell.press("escape");
        assert_eq!(pair.note_selection(&mut shell), caret);
        shell.press("shift-f10");
        assert!(shell.expect_unclipped("Edit label").top() >= home_line.bottom());
        shell.click("Edit label");
        assert_eq!(pair.note_selection(&mut shell), 9..13);
        shell.press("shift-f10");
        shell.click("Remove link");
        assert_eq!(pair.note_text(&mut shell), "Home\n\nAt dusk");
        shell.press("ctrl-z");
        assert_eq!(pair.note_text(&mut shell), "[[Verori|Home]]\n\nAt dusk");

        let dusk = words.find("dusk").unwrap();
        // Shift+F10 on a focused link has no pointer. Neither paste command
        // may replace the selection left behind in the other paragraph.
        for action in ["Paste", "Paste as plain text"] {
            pair.reset(&mut shell, Which::Note, words, dusk..dusk + 4, false);
            let ring = format!("{}Verori", crate::gui::kit::markdown::FOCUSED);
            shell.press("shift-tab");
            shell.expect_unclipped(&ring);
            assert_eq!(pair.note_selection(&mut shell), dusk..dusk + 4);
            shell.update(|_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("See ".to_owned()));
            });
            shell.press("shift-f10");
            shell.click(action);
            assert_eq!(
                pair.note_text(&mut shell),
                format!("See {words}"),
                "{action}"
            );
            shell.press("ctrl-z");
            assert_eq!(pair.note_text(&mut shell), words);
        }
        pair.reset_note_at(&mut shell, words, dusk);
        shell.press("ctrl-b");
        assert!(shell.shows_text("Bold"));
        shell.press("ctrl-i");
        assert!(shell.shows_text("Bold and italic"));
        shell.press("right");
        assert!(!shell.shows_text("Bold and italic"));
        for pointer in [false, true] {
            if pointer {
                let at = line(&mut shell, dusk + 2).center();
                right(&mut shell, at);
            } else {
                shell.press("shift-f10");
            }
            shell.expect_unclipped("Paste");
            shell.expect_unclipped("Select all");
            shell.press("escape");
        }
        shell.press("ctrl-a ctrl-b");
        assert!(shell.shows_text("Select words in one paragraph."));
        assert_eq!(pair.note_text(&mut shell), words);
        pair.reset(&mut shell, Which::Note, words, dusk..dusk + 4, false);
        let middle = line(&mut shell, dusk + 2);
        right(&mut shell, middle.center());
        assert!(shell.expect_unclipped("Bold").top() >= middle.bottom());
        assert!(
            shell.read_window(|window, cx| pair
                .note
                .input(cx)
                .read(cx)
                .has_selection_focus(window, cx)),
            "the selected word stays highlighted while the menu has the keyboard"
        );
        for action in [
            "Bold",
            "Italic",
            "Link",
            "Cut",
            "Copy",
            "Paste",
            "Select all",
        ] {
            shell.expect_unclipped(action);
        }
        shell.capture(&format!("note-actions__04-selection__{width}x1080"));
        shell.click("Bold");
        assert_eq!(
            pair.note_text(&mut shell),
            words.replace("dusk", "**dusk**")
        );
        assert_eq!(pair.note_selection(&mut shell), dusk + 2..dusk + 6);
        shell.press("shift-f10");
        shell.expect_unclipped("Bold (checked)");
        shell.capture(&format!("note-actions__05-bold__{width}x1080"));
        shell.press("escape ctrl-z");
        assert_eq!(pair.note_text(&mut shell), words);
        assert_eq!(pair.note_selection(&mut shell), dusk..dusk + 4);
        shell.press("shift-f10 down enter");
        assert_eq!(pair.note_text(&mut shell), words.replace("dusk", "*dusk*"));
        shell.press("ctrl-z shift-f10");
        shell.click("Link");
        assert!(shell.in_window(|_, cx| pair.note.link_rows(cx).is_some()));
        shell.press("escape f1");
        for command in [
            "Toggle bold",
            "Toggle italic",
            "Link selected words or change the link at the caret",
            "Follow the link at the caret",
            "Switch between Source and Formatted throughout this editor",
            "Move a list item one level in",
            "Move a list item one level out",
            "Clear the selection. Press Tab next to leave the note",
            "Find a note to link",
            "Paste as plain text",
            "Redo the last edit",
        ] {
            assert!(shell.shows_text(command), "{command} is in F1");
        }
        shell.capture(&format!("note-actions__06-keys__{width}x1080"));
        shell.press("escape");
        pair.reset_note_at(&mut shell, "See [[Nowhere]].", 8);
        let missing = line(&mut shell, 8).center();
        hover(&mut shell, missing);
        assert!(
            shell.shows_text("Ctrl+click or Ctrl+Enter to choose a destination."),
            "a missing link offers repair on hover"
        );
        let key = shell.update(|_, _, cx| gpui::Modifiers::secondary_key(cx));
        shell.click_at_with(missing, key);
        shell.expect_unclipped("Choose existing");
        shell.press("escape shift-f10");
        shell.expect_no_target("Follow link", "a missing target cannot be followed");
        shell.press("escape ctrl-enter");
        shell.expect_unclipped("Choose existing");
        shell.press("escape");
        std::fs::write(shell.campaign().path.join("Nowhere.md"), "# Nowhere\n").unwrap();
        shell.reload_index(None);
        hover(&mut shell, missing);
        assert!(
            shell.shows_text("Click to edit. Ctrl+click or Ctrl+Enter to open."),
            "indexing restores the open hint"
        );
        shell.press("shift-f10");
        shell.expect_unclipped("Follow link");
        // This isolated editor does not render the Lookup panel. Close it explicitly
        // between activations so that each path must open the indexed note itself.
        shell.press("escape");
        shell.update_app(|app| app.lookup.close());
        shell.press("ctrl-enter");
        assert!(shell.lookup_open(), "Ctrl+Enter follows the indexed note");
        shell.update_app(|app| app.lookup.close());
        shell.click_at_with(missing, key);
        assert!(shell.lookup_open(), "Ctrl+click follows the indexed note");
    }
}

#[test]
fn spelling_in_drawn_words_and_source() {
    for width in [960, 1200] {
        let mut shell = Shell::sized(
            &format!("spelling-{width}"),
            Seed::Campaign,
            width as f32,
            800.,
        );
        let words = "Cross the **brdge**. `zzcode` [gate](zzurl) [[Rook#Brdgezz]] 2d20\n\nFind Zyrrith.\n\n| Watch `zzcell` |\n| --- |\n| brdge |";
        let pair = show(&mut shell, words);
        let marks = |shell: &mut Shell| {
            shell.read_window(|window, _| {
                window
                    .painted_underlines()
                    .iter()
                    .filter(|line| line.wavy.as_bool())
                    .count()
            })
        };
        assert_eq!(marks(&mut shell), 3, "two prose words and a table cell");
        let hit = |shell: &mut Shell, word: &str| {
            shell.inspect(|cx| {
                let state = pair.note.0.read(cx);
                state
                    .spelling_marks()
                    .find(|mark| &state.read().words[mark.range.clone()] == word)
                    .unwrap_or_else(|| panic!("missing underline for {word}"))
                    .bounds
                    .center()
            })
        };
        let at = hit(&mut shell, "Zyrrith");
        shell.pointer_batch(pointer::click(at, Right, Default::default(), 1).into());
        shell.click("Add to campaign words");
        assert_eq!(marks(&mut shell), 2, "the campaign accepts a custom word");
        let path = shell.read_app(|app| {
            app.campaigns
                .active_campaign()
                .unwrap()
                .path
                .join(splat_content_ui::spelling::FILE)
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Zyrrith\n");
        let note = pair.note.clone();
        // A second editor races a sync. Its warning must not take this editor's Undo.
        shell.in_window(|window, cx| {
            use crate::gui::kit::spelling;
            let second = NoteHandle::new("", window, cx);
            std::fs::write(&path, "Outside\n").unwrap();
            spelling::change(second.0.entity_id(), Some("Kyrvax"), window, cx);
            let (added, problem) = spelling::result(second.0.entity_id(), window, cx);
            assert!(added.is_none() && problem.is_some());
            assert_eq!(
                spelling::result(note.0.entity_id(), window, cx).0,
                Some("Zyrrith")
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "Outside\n");
            std::fs::write(&path, "Zyrrith\n").unwrap();
        });
        shell.in_window(|window, cx| {
            note.set_caret(words.find("brdge").unwrap() + 2, window, cx);
            note.focus(window, cx);
        });
        assert_eq!(marks(&mut shell), 2, "the mark stays in the open block");
        shell.press("shift-f10");
        shell.expect_bounds("bridge", "suggestions open at the caret");
        shell.capture(&format!("note-spelling__menu__{width}x800"));
        shell.click("bridge");
        assert_eq!(
            *pair.note_words.borrow(),
            words.replacen("brdge", "bridge", 1)
        );
        assert_eq!(marks(&mut shell), 1);
        shell.click("Undo add “Zyrrith”");
        assert!(!path.exists());
        assert_eq!(marks(&mut shell), 2, "word Undo keeps the other correction");
        shell.in_window(|window, cx| note.focus(window, cx));
        shell.press("ctrl-z");
        assert_eq!(*pair.note_words.borrow(), words);

        let cell = shell.text_bounds(|s| s == "brdge").expect("drawn cell");
        shell.click_at(cell.center());
        assert!(shell.inspect(|cx| note.model(cx, |model| model.active_cell().is_some())));
        shell.press("shift-f10");
        shell.expect_bounds("Insert row below", "cell actions remain available");
        shell.expect_bounds("bridge", "cell suggestions");
        for action in ["Cut", "Copy", "Paste", "Paste as plain text", "Select all"] {
            shell.expect_unclipped(action);
        }
        let add = shell.expect_bounds("Add to campaign words", "the spelling group");
        let insert = shell.expect_bounds("Insert row above", "the table group");
        let below = shell.expect_bounds("Insert row below", "the next action");
        assert!(
            insert.top() - add.bottom() > below.top() - insert.bottom(),
            "a rule separates spelling from table actions"
        );
        shell.capture(&format!("note-spelling__cell__{width}x800"));
        shell.press("end");
        shell.expect_unclipped("Edit table as source");
        shell.press("escape");
        let wrapped = "W".repeat(60);
        pair.reset_note_at(&mut shell, &wrapped, 2);
        assert!(marks(&mut shell) >= 2, "both rows of a wrapped word");
        shell.press("shift-f10");
        shell.expect_bounds("Add to campaign words", "wrapped word at the caret");
        shell.press("escape");
        // A rename in the same folder changes the accepted words without a dictionary edit.
        let rename = |shell: &mut Shell, name: &str| {
            let campaign = shell.campaign();
            shell.update_and_notify(|root| {
                let campaigns = &mut root.app.campaigns;
                campaigns.start_edit(&campaign, false);
                campaigns.set_form_name(name);
                campaigns.commit_form();
            });
            assert_eq!(shell.campaign().name, name);
        };
        rename(&mut shell, "The Kyrvax Marches");
        pair.reset_note_at(&mut shell, "Kyrvax Zyrrith", 0);
        assert_eq!(marks(&mut shell), 1);
        hit(&mut shell, "Zyrrith");
        rename(&mut shell, "The Zyrrith Marches");
        assert_eq!(marks(&mut shell), 1);
        hit(&mut shell, "Kyrvax");
        assert!(!path.exists());
        let long = format!("brdge\n\n{}Distantzz", "Quiet water.\n\n".repeat(1000));
        // Start at the top. Replacing an open draft can show its end for a frame
        // before the test moves the caret, which legitimately checks the last word.
        drop(shell);
        let mut shell = Shell::sized(
            &format!("spelling-long-{width}"),
            Seed::Campaign,
            width as f32,
            800.,
        );
        let pair = show(&mut shell, &long);
        assert_eq!(marks(&mut shell), 1);
        assert!(
            !shell.read_window(|w, cx| crate::gui::kit::spelling::checked("Distantzz", w, cx)),
            "no lookup for distant prose"
        );
        shell.in_window(|window, cx| {
            pair.note.set_caret(long.len(), window, cx);
            pair.note.focus(window, cx);
        });
        assert!(
            shell.read_window(|w, cx| crate::gui::kit::spelling::checked("Distantzz", w, cx)),
            "the last word is checked when it comes into view"
        );
    }
}
