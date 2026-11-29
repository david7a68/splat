//! A session note's words and their history generation. The note editor keeps one Undo history
//! per generation: words that change within a generation are the note's own write (one Undo
//! step), and a new generation ends the history.
//!
//! The words change only through two writes, so no change can forget to say which it is:
//! [`NoteBody::own`] (the DM's typing, an act's insert, a renamed link: the generation stays) and
//! [`NoteBody::other`] (a load, a reload, a discard, a page write that must end Undo: a new
//! generation). A copy keeps the generation: an act that writes a copy of the open note writes
//! the note's own words.
use crate::design::text_draft::TextDraft;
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

impl NoteBody {
    /// Words as they were loaded: a new generation.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: TextDraft::new(text),
            generation: next_generation(),
        }
    }

    /// The history generation (`NoteEditor::load`).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The note's own write: the generation stays, and the editor keeps its Undo history under it.
    pub fn own<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        write(&mut self.text)
    }

    /// A write from elsewhere (a reload, a discard, a page write that must end Undo): a new
    /// generation, so the editor's history ends there.
    pub fn other<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        self.generation = next_generation();
        write(&mut self.text)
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
