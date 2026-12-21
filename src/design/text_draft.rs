//! A document's text with an identity and a revision, so a reader knows unchanged words by key.
use super::memo::Revision;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DraftId(u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DraftKey {
    draft: DraftId,
    revision: Revision,
}

impl DraftKey {
    pub fn draft(self) -> DraftId {
        self.draft
    }

    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&self.draft.0.to_le_bytes());
        bytes[8..].copy_from_slice(&self.revision.value().to_le_bytes());
        bytes
    }
}

/// The last answer of [`TextDraft::same_as`], for the two revisions it compared.
pub type KeptCompare = std::cell::Cell<Option<(Revision, Revision, bool)>>;

/// The words change only through these methods, each a new revision. A clone is another document.
#[derive(Debug)]
pub struct TextDraft {
    key: DraftKey,
    text: String,
    shared: OnceLock<Arc<str>>,
}

impl TextDraft {
    pub fn new(text: impl Into<String>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            key: DraftKey {
                draft: DraftId(NEXT.fetch_add(1, Ordering::Relaxed)),
                revision: Revision::next(),
            },
            text: text.into(),
            shared: OnceLock::new(),
        }
    }

    pub fn copy_as_new(&self) -> Self {
        self.clone()
    }

    pub fn key(&self) -> DraftKey {
        self.key
    }

    pub fn revision(&self) -> Revision {
        self.key.revision
    }

    pub fn same_words(&self, other: &str) -> bool {
        self.text == other
    }

    /// Whether the words are `words`, the value of revision `other`: compared once per pair.
    pub fn same_as(&self, other: Revision, words: &str, kept: &KeptCompare) -> bool {
        match kept.get() {
            Some((draft, saved, same)) if (draft, saved) == (self.revision(), other) => same,
            _ => {
                let same = self.same_words(words);
                kept.set(Some((self.revision(), other, same)));
                same
            }
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn shared(&self) -> Arc<str> {
        self.shared
            .get_or_init(|| self.text.as_str().into())
            .clone()
    }

    /// Gives back the words it replaced.
    pub fn replace(&mut self, text: impl Into<String>) -> String {
        let text = text.into();
        self.edit(|words| std::mem::replace(words, text))
    }

    pub fn push_str(&mut self, text: &str) {
        if !text.is_empty() {
            self.edit(|words| words.push_str(text));
        }
    }

    pub fn edit<R>(&mut self, change: impl FnOnce(&mut String) -> R) -> R {
        let result = change(&mut self.text);
        self.shared = OnceLock::new();
        self.key.revision = Revision::next();
        result
    }

    pub fn clear(&mut self) {
        self.edit(String::clear);
    }

    pub fn into_string(self) -> String {
        self.text
    }
}

impl Clone for TextDraft {
    fn clone(&self) -> Self {
        Self::new(self.text.clone())
    }
}

impl From<String> for TextDraft {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl From<&str> for TextDraft {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl std::fmt::Display for TextDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl Default for TextDraft {
    fn default() -> Self {
        Self::new("")
    }
}

impl std::ops::Deref for TextDraft {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}
