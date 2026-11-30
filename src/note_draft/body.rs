//! A note's words and their history generation (a session note's, a world entry's text). The
//! note editor keeps one Undo history per generation: words that change within a generation are
//! the note's own write (one step of the text history), and a new generation ends the history.
//!
//! The words change only through three writes, and the write decides who owns the Undo, so no
//! write can have two owners or none:
//! - [`NoteBody::own`]: the note's own write (the DM's typing, a picker's line, an insert at the
//!   caret). Ctrl+Z takes it back; nothing else does.
//! - [`NoteBody::act`]: an act with its own result line and `Undo …`. The text history ends, and
//!   the write gives the [`ActUndo`] the act's Undo record is built from. It is `#[must_use]`,
//!   and `let _ =` of it is denied in the drafts' code, so an act cannot drop its Undo.
//!   [`NoteBody::undo_act`] is that Undo's write: it, too, ends the text history.
//! - [`NoteBody::loaded`]: words from the file (a load, a reload, a discard). No Undo.
//!
//! Line endings are not words: each write turns `\r\n` and a lone `\r` into `\n`
//! (`normalise_line_endings`, the note editor model's own), so no body holds a `\r`. A note
//! Splat saves has `\n` line endings; loading alone changes no file and asks for no save.
//!
//! A copy keeps the generation.
use crate::design::text_draft::TextDraft;
use crate::note_editor::normalise_line_endings;
use std::sync::atomic::{AtomicU64, Ordering};

/// The words and their generation. Reading goes through `Deref` to the words' draft.
#[derive(Debug)]
pub struct NoteBody {
    text: TextDraft,
    generation: u64,
}

/// A generation no body has had.
fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A load no body's words have had: a second editor of the same words takes it when the other
/// editor wrote, so its own history ends there (a world entry's text open in two readers).
pub fn fresh_generation() -> u64 {
    next_generation()
}

impl NoteBody {
    /// Words as they were loaded: a new generation.
    pub fn new(text: impl Into<String>) -> Self {
        let mut body = Self {
            text: TextDraft::new(String::new()),
            generation: 0,
        };
        let text = text.into();
        let _ = body.loaded(move |draft| draft.replace(text));
        body
    }

    /// After a write: its line endings become `\n`.
    fn normalise(&mut self) {
        if let std::borrow::Cow::Owned(normal) = normalise_line_endings(self.text.as_str()) {
            let _ = self.text.replace(normal);
        }
    }

    /// The history generation (`NoteEditor::load`).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The note's own write: the generation stays, and the editor keeps its Undo history under
    /// it (Ctrl+Z takes this write back).
    pub fn own<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        let result = write(&mut self.text);
        self.normalise();
        result
    }

    /// An act's write: the editor's history ends here, and the act's Undo is built from what
    /// comes back (the only way to build it).
    pub fn act(&mut self, write: impl FnOnce(&mut TextDraft)) -> ActUndo {
        let before = self.text.as_str().to_owned();
        self.generation = next_generation();
        write(&mut self.text);
        self.normalise();
        ActUndo {
            before,
            after: self.text.as_str().to_owned(),
        }
    }

    /// An act's Undo: the words before the act come back while the words are the ones it left.
    /// The editor's history ends here too. False, and nothing changes, when the words differ.
    pub fn undo_act(&mut self, act: &ActUndo) -> bool {
        if !self.text.same_words(&act.after) {
            return false;
        }
        self.generation = next_generation();
        let _ = self.text.replace(act.before.clone());
        true
    }

    /// Words from the file (a load, a reload, a discard): a new generation, and no Undo.
    pub fn loaded<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        self.generation = next_generation();
        let result = write(&mut self.text);
        self.normalise();
        result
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

/// A copy is another document of the same words (`TextDraft::copy_as_new`) in the same
/// generation.
impl Clone for NoteBody {
    fn clone(&self) -> Self {
        Self {
            text: self.text.copy_as_new(),
            generation: self.generation,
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
