//! A session note's words: the draft owns them, with their revision, a short log of changes and
//! the one typing history (`history::Versions`). One note, one history, whichever view of it is
//! drawn (the page's editor, the Notes panel's) or none. A view keeps the words only as a cache
//! at a revision and follows the draft by its log ([`NoteBody::snapshot`]); it never decides
//! what a difference means.
//!
//! The words change only through these writes, and the write decides who owns the Undo, so no
//! write can have two owners or none:
//! - [`NoteBody::edit`]: the DM's edit from a view (a range and its new text), at the revision
//!   the view holds. One step of the typing history by the joining rule; when the draft moved
//!   on, the edit is carried to the words now (`history::Applied::carried`): the DM's words are
//!   never dropped.
//! - [`NoteBody::own`] (and [`NoteBody::own_words`], which states the selection it leaves): the
//!   app's own write (a picker's line, an insert at the caret). One closed step of the typing
//!   history, recorded here whether or not an editor is drawn. Ctrl+Z takes it back.
//! - [`NoteBody::act`]: an act with its own result line and `Undo …`. The typing history ends,
//!   and the write gives the [`ActUndo`] the act's Undo record is built from. It is
//!   `#[must_use]`, and `let _ =` of it is denied in the sessions code, so an act cannot drop its
//!   Undo. [`NoteBody::undo_act`] is that Undo's write: it, too, ends the typing history.
//! - [`NoteBody::loaded`]: words from the file (a load, a reload, a discard). No Undo.
//! - [`NoteBody::undo`] and [`NoteBody::redo`]: a step of the typing history, with the selection
//!   it puts back.
//!
//! Each write takes a fresh revision (unique in the process), and a value kept from the words
//! beyond one event is a [`Place`]: made only for the revision it was taken at, and read back
//! only while the words are that revision.
//!
//! Line endings are not words: each write turns `\r\n` and a lone `\r` into `\n`
//! (`normalise_line_endings`, the note editor model's own), so no body holds a `\r`, and a write
//! that had to normalise moves the selection it was given through that change. A note Splat
//! saves has `\n` line endings; loading alone changes no file and asks for no save.
//!
//! A copy keeps the revision and the history.
use crate::design::text_draft::TextDraft;
use crate::note_editor::history::{
    Applied, BodyRevision, Edit, Place, Snapshot, Stepped, Versions,
};
use std::ops::Range;
use std::sync::OnceLock;

/// The words, their revision, log and typing history. Reading goes through `Deref` to the words'
/// draft.
#[derive(Debug)]
pub struct NoteBody {
    text: TextDraft,
    versions: Versions,
    /// The snapshot of this revision, made once when a view asks (`snapshot`).
    snapshot: OnceLock<Snapshot>,
    /// The headings of this revision's words, read once when a feature asks (`headings`).
    headings: OnceLock<std::sync::Arc<crate::note_draft::headings::Headings>>,
    /// The Timeline event ids this revision's words link to, read once when a feature asks
    /// (`mentions`).
    mentions: OnceLock<Vec<String>>,
    /// How many words this revision's words show, counted once when a view asks (`word_count`).
    counted: OnceLock<usize>,
}

impl NoteBody {
    /// Words as they were loaded: a fresh revision, no history.
    pub fn new(text: impl Into<String>) -> Self {
        let mut body = Self {
            text: TextDraft::new(String::new()),
            versions: Versions::new(),
            snapshot: OnceLock::new(),
            headings: OnceLock::new(),
            mentions: OnceLock::new(),
            counted: OnceLock::new(),
        };
        let text = text.into();
        let _ = body.loaded(move |draft| draft.replace(text));
        body
    }

    /// The words' revision now.
    pub fn revision(&self) -> BodyRevision {
        self.versions.revision()
    }

    /// The words, their revision and the log that leads to them: what a view follows. Made once
    /// per revision.
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot
            .get_or_init(|| self.versions.snapshot(self.text.as_str()))
            .clone()
    }

    /// How many steps Undo and Redo can take.
    pub fn steps(&self) -> (usize, usize) {
        self.versions.steps()
    }

    /// Whether the typing history's steps replay to the words (tests).
    pub fn replays(&self) -> bool {
        self.versions.replays(self.text.as_str())
    }

    /// The bytes `range` of the words at revision `at`, kept for a later event: `None` unless
    /// `at` is the revision now.
    pub fn place(&self, at: BodyRevision, range: Range<usize>) -> Option<Place> {
        self.versions.place(self.text.as_str(), at, range)
    }

    /// The bytes `range` of the words now, kept for a later event.
    pub fn place_now(&self, range: Range<usize>) -> Option<Place> {
        self.place(self.revision(), range)
    }

    /// A kept place, while the words are the revision it was kept at; else `None`.
    pub fn read(&self, place: &Place) -> Option<Range<usize>> {
        self.versions.read(place)
    }

    /// After every write: the snapshot is of the old words.
    fn wrote(&mut self) {
        self.snapshot = OnceLock::new();
        self.headings = OnceLock::new();
        self.mentions = OnceLock::new();
        self.counted = OnceLock::new();
    }

    /// The headings of the words now (`crate::sessions::headings`): read once per revision, so
    /// every feature that finds a section in the draft's words shares one parse.
    pub fn headings(&self) -> std::sync::Arc<crate::note_draft::headings::Headings> {
        std::sync::Arc::clone(self.headings.get_or_init(|| {
            std::sync::Arc::new(crate::note_draft::headings::headings(self.as_str()))
        }))
    }

    /// How many words the note shows now (`word_count`), counted once per revision: a frame
    /// that changes nothing reads the kept count.
    pub fn word_count(&self) -> usize {
        *self.counted.get_or_init(|| word_count(self.as_str()))
    }

    /// The Timeline event ids the words now link to (`referenced_ids`), read once per revision.
    pub fn mentions(&self) -> &[String] {
        self.mentions
            .get_or_init(|| splat_campaign::timeline::referenced_ids(self.as_str()))
    }

    /// The DM's edit from a view whose words are revision `base` (see the module).
    pub fn edit(&mut self, base: BodyRevision, edit: Edit) -> Applied {
        let versions = &mut self.versions;
        let applied = self.text.edit(|words| versions.edit(words, base, edit));
        self.wrote();
        applied
    }

    /// The DM's edit as the page changed it before recording it (`Versions::edit_stating`): one
    /// step of the typing history, which one Ctrl+Z takes back whole.
    pub fn edit_stating(&mut self, base: BodyRevision, edit: Edit) -> Applied {
        let versions = &mut self.versions;
        let applied = self
            .text
            .edit(|words| versions.edit_stating(words, base, edit));
        self.wrote();
        applied
    }

    /// The app's own write: one closed step of the typing history, which Ctrl+Z takes back. Each
    /// view keeps its selection against the change.
    pub fn own<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        let mut scratch = TextDraft::new(self.text.as_str().to_owned());
        let result = write(&mut scratch);
        let _ = self.own_words(scratch.into_string(), None);
        result
    }

    /// The app's own write of the whole words, `after` the selection it leaves (bytes of the new
    /// words; `None`: each view keeps its place against the changes). False, and nothing
    /// changes, when the words are the same.
    pub fn own_words(
        &mut self,
        words: impl Into<String>,
        after: Option<(Range<usize>, bool)>,
    ) -> bool {
        let words = words.into();
        let versions = &mut self.versions;
        let changed = self.text.edit(|text| versions.own(text, &words, after));
        if changed {
            self.wrote();
        }
        changed
    }

    /// A write that ends the typing history (an act, its Undo, words from the file: `load`).
    fn reset<R>(&mut self, load: bool, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        let mut scratch = TextDraft::new(self.text.as_str().to_owned());
        let result = write(&mut scratch);
        let words = scratch.into_string();
        let versions = &mut self.versions;
        self.text.edit(|text| {
            if load {
                versions.loaded(text, &words)
            } else {
                versions.reset(text, &words)
            }
        });
        self.wrote();
        result
    }

    /// An act's write: the typing history ends here, and the act's Undo is built from what comes
    /// back (the only way to build it).
    pub fn act(&mut self, write: impl FnOnce(&mut TextDraft)) -> ActUndo {
        let before = self.text.as_str().to_owned();
        self.reset(false, write);
        ActUndo {
            before,
            after: self.text.as_str().to_owned(),
        }
    }

    /// A rewards act's write (F7), or its Undo's: an act's write whose Undo is the draft's
    /// rewards record (`Draft::undo_rewards`), so no `ActUndo` is built. The typing history ends.
    pub fn rewards_act(&mut self, words: String) {
        self.reset(false, move |text| {
            let _ = text.replace(words);
        });
    }

    /// An act's Undo: the words before the act come back while the words are the ones it left.
    /// The typing history ends here too. False, and nothing changes, when the words differ.
    pub fn undo_act(&mut self, act: &ActUndo) -> bool {
        if !self.text.same_words(&act.after) {
            return false;
        }
        let before = act.before.clone();
        self.reset(false, move |text| {
            let _ = text.replace(before);
        });
        true
    }

    /// Words from the file (a load, a reload, a discard): the typing history ends, no Undo, and
    /// a new load (`Snapshot::load`: a view takes what a load gives, such as the Notes panel's
    /// window, again).
    pub fn loaded<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        self.reset(true, write)
    }

    /// Ctrl+Z: the typing history's last step, with the selection it puts back.
    pub fn undo(&mut self) -> Option<Stepped> {
        let versions = &mut self.versions;
        let stepped = self.text.edit(|words| versions.undo(words));
        self.wrote();
        stepped
    }

    /// Ctrl+Y: the step Undo took back last.
    pub fn redo(&mut self) -> Option<Stepped> {
        let versions = &mut self.versions;
        let stepped = self.text.edit(|words| versions.redo(words));
        self.wrote();
        stepped
    }
}

/// What an act's write left, and what it took: the act's Undo record is built from it
/// (`NoteUndo`, a plan line's or a removed group's Undo). Only [`NoteBody::act`] makes one.
#[must_use = "an act’s write ends the text history: keep its Undo"]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActUndo {
    before: String,
    after: String,
}

impl ActUndo {
    /// The words before the act.
    pub fn before(&self) -> &str {
        &self.before
    }

    /// The words the act left.
    pub fn after(&self) -> &str {
        &self.after
    }
}

/// A copy is another document of the same words (`TextDraft::copy_as_new`) at the same
/// revision, with the same history.
impl Clone for NoteBody {
    fn clone(&self) -> Self {
        Self {
            text: self.text.copy_as_new(),
            versions: self.versions.clone(),
            snapshot: self.snapshot.clone(),
            headings: self.headings.clone(),
            mentions: self.mentions.clone(),
            counted: self.counted.clone(),
        }
    }
}

impl std::ops::Deref for NoteBody {
    type Target = TextDraft;
    fn deref(&self) -> &TextDraft {
        &self.text
    }
}

/// The words.
impl std::fmt::Display for NoteBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text.fmt(f)
    }
}

impl NoteBody {
    /// The words, as the body ends.
    pub fn into_string(self) -> String {
        self.text.into_string()
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a note's words were counted on this thread (`word_count`): a test reads it,
/// and a frame where nothing changed counts none.
#[cfg(any(test, feature = "test-support"))]
pub fn words_counted() -> usize {
    COUNTED.with(std::cell::Cell::get)
}

/// The words `body` shows, as the Reader's parse reads them (`note_editor::parse`): the runs of
/// letters between blanks in its text and code. The marks are no words, so `**bold** word` is
/// two and a link counts its label, not its target; a block's end and a line break end a word.
/// O(the words), once per revision (`NoteBody::word_count`).
pub fn word_count(body: &str) -> usize {
    #[cfg(any(test, feature = "test-support"))]
    COUNTED.with(|counted| counted.set(counted.get() + 1));
    use pulldown_cmark::Event;
    let mut count = 0;
    // Whether the last letter read was inside a word: a mark between two letters joins them.
    let mut inside = false;
    for (event, _) in crate::note_editor::parse(body) {
        let text = match &event {
            Event::Text(text) | Event::Code(text) => text,
            Event::Start(_) | Event::End(_) => {
                // A block's edges end a word; an inline mark (`**`, a link) does not.
                if !matches!(
                    &event,
                    Event::Start(
                        pulldown_cmark::Tag::Emphasis
                            | pulldown_cmark::Tag::Strong
                            | pulldown_cmark::Tag::Strikethrough
                            | pulldown_cmark::Tag::Link { .. }
                    ) | Event::End(
                        pulldown_cmark::TagEnd::Emphasis
                            | pulldown_cmark::TagEnd::Strong
                            | pulldown_cmark::TagEnd::Strikethrough
                            | pulldown_cmark::TagEnd::Link
                    )
                ) {
                    inside = false;
                }
                continue;
            }
            _ => {
                inside = false;
                continue;
            }
        };
        for letter in text.chars() {
            if letter.is_whitespace() {
                inside = false;
            } else if !inside {
                inside = true;
                count += 1;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words a note shows: the marks are no words and join none, a link counts its label,
    /// a block's end ends a word, and another script's words count as their blanks part them.
    #[test]
    fn the_words_a_note_shows_are_counted_once_a_revision() {
        assert_eq!(word_count(""), 0);
        assert_eq!(word_count("# The Ford\n\nThe **bold** word."), 5);
        assert_eq!(
            word_count("**half**way and [the gate](https://gate.example)"),
            4
        );
        assert_eq!(
            word_count("- one\n- two\n\n| a | b |\n| - | - |\n| c | d |"),
            6
        );
        assert_eq!(word_count("Café 東京 🐉"), 3);
        let mut body = NoteBody::new("One two.");
        let counted = words_counted();
        assert_eq!(body.word_count(), 2);
        assert_eq!(body.word_count(), 2);
        assert_eq!(words_counted(), counted + 1, "once for the revision");
        assert!(body.own_words("One two three.", None));
        assert_eq!(body.word_count(), 3, "counted again after an edit");
    }
}
