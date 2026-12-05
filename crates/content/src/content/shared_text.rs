use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, ops::Deref, sync::Arc};

/// Text that can share the original file with a parsed view of its body.
#[derive(Clone)]
pub struct SharedText(Storage);

#[derive(Clone)]
enum Storage {
    Embedded(&'static str),
    Read { text: Arc<str>, start: usize },
}

impl SharedText {
    pub fn embedded(text: &'static str) -> Self {
        Self(Storage::Embedded(text))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            Storage::Embedded(text) => text,
            Storage::Read { text, start } => &text[*start..],
        }
    }

    /// A suffix of the original bytes. The parser supplies a length at a character boundary.
    pub(super) fn suffix(&self, len: usize) -> Self {
        match &self.0 {
            Storage::Embedded(text) => Self::embedded(&text[text.len() - len..]),
            Storage::Read { text, .. } => Self(Storage::Read {
                start: text.len() - len,
                text: Arc::clone(text),
            }),
        }
    }
}

impl Default for SharedText {
    fn default() -> Self {
        Self::embedded("")
    }
}

impl From<Arc<str>> for SharedText {
    fn from(text: Arc<str>) -> Self {
        Self(Storage::Read { text, start: 0 })
    }
}

impl From<String> for SharedText {
    fn from(text: String) -> Self {
        Arc::<str>::from(text).into()
    }
}

impl From<&str> for SharedText {
    fn from(text: &str) -> Self {
        Arc::<str>::from(text).into()
    }
}

impl Deref for SharedText {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for SharedText {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for SharedText {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for SharedText {}

impl fmt::Display for SharedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

impl fmt::Debug for SharedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

impl Serialize for SharedText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SharedText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Arc::<str>::deserialize(deserializer).map(Self::from)
    }
}
