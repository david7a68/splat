//! The words of World and the Library catalogue until they use plain strings. Add no user.
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sentence(pub Cow<'static, str>);

impl Sentence {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Sentence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[macro_export]
macro_rules! sentence {
    ($words:literal $(,)?) => {
        $crate::outcome::Sentence(::std::borrow::Cow::Borrowed($words))
    };
    ($words:literal, $($value:expr),+ $(,)?) => {
        $crate::outcome::Sentence(::std::borrow::Cow::Owned(::std::format!($words, $($value),+)))
    };
}

pub struct ChoiceWords(pub String);

impl ChoiceWords {
    pub fn whole_objects(self) -> Self {
        self
    }

    pub fn label(&self) -> String {
        self.0.clone()
    }
}

#[macro_export]
macro_rules! choice {
    ($words:literal, $($value:expr),+ $(,)?) => {
        $crate::outcome::ChoiceWords(::std::format!($words, $($value),+))
    };
}

pub enum Severity {
    NeedsFixing,
}

pub trait Fault {
    fn severity(&self) -> Severity;
    fn cause(&self) -> Sentence;
}

#[derive(Clone, Copy)]
pub enum Verb {
    Add,
    Change,
    Create,
    Delete,
    Discard,
    Overwrite,
    Reload,
    Rename,
    Reopen,
    Tick,
}

pub struct UndoStep(Cow<'static, str>);

impl UndoStep {
    pub const fn words(words: &'static str) -> Self {
        Self(Cow::Borrowed(words))
    }

    pub fn of(verb: Verb, object: impl std::fmt::Display) -> Self {
        let verb = match verb {
            Verb::Add => "add",
            Verb::Change => "change to",
            Verb::Create => "create",
            Verb::Delete => "delete",
            Verb::Discard => "discard of",
            Verb::Overwrite => "overwrite",
            Verb::Reload => "reload",
            Verb::Rename => "rename",
            Verb::Reopen => "reopen",
            Verb::Tick => "tick",
        };
        Self(format!("Undo {verb} {object}").into())
    }

    pub fn label(&self) -> String {
        self.0.to_string()
    }
}
