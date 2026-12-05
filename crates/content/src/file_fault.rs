//! Plain words for a file, a folder or a program that the system refuses: the one owner of these
//! words for every crate.
//!
//! The DM reads what Splat could not do, to which file, why in plain words, and how to recover.
//! The kind of fault comes from the system error's KIND, never from its words. The system's own
//! words (`Permission denied (os error 13)`, `stream did not contain valid UTF-8`) never stand
//! alone: a kind that has plain words drops them, and an unknown kind adds them at the end, in
//! brackets, without the error number. Nothing here changes a file.
use std::{borrow::Cow, io, path::Path};

/// What went wrong, from the system error's kind. Never from its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The bytes are not UTF-8 text.
    NotText,
    ReadDenied,
    WriteDenied,
    /// The disk or file system takes no writes at all (mounted read-only).
    ReadOnly,
    Gone,
    Exists,
    DiskFull,
    /// Another program holds the file.
    Busy,
    CannotRead,
    CannotWrite,
}

/// What Splat tried to do with the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Read,
    Save,
    Delete,
    MakeFolder,
}

impl Act {
    fn verb(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Save => "save",
            Self::Delete => "delete",
            Self::MakeFolder => "make the folder",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFault {
    /// The file as the DM knows it: a path relative to the campaign, or a folder.
    pub path: String,
    pub kind: Kind,
    pub act: Act,
    /// The system's words, for Technical details, and in brackets for an unknown kind.
    pub system: String,
}

impl FileFault {
    /// A failed read of `path`.
    pub fn read(path: &str, error: &io::Error) -> Self {
        let kind = match error.kind() {
            io::ErrorKind::InvalidData => Kind::NotText,
            io::ErrorKind::PermissionDenied => Kind::ReadDenied,
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Kind::Gone,
            io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Kind::Busy,
            _ => Kind::CannotRead,
        };
        Self::new(path, kind, Act::Read, error)
    }

    /// A failed write of `path`, or of the folder that holds it.
    pub fn write(path: &str, error: &io::Error) -> Self {
        Self::new(path, write_kind(error), Act::Save, error)
    }

    /// A failed removal of `path`.
    pub fn delete(path: &str, error: &io::Error) -> Self {
        Self::new(path, write_kind(error), Act::Delete, error)
    }

    /// A folder at `path` that the system did not make.
    pub fn make_folder(path: &str, error: &io::Error) -> Self {
        Self::new(path, write_kind(error), Act::MakeFolder, error)
    }

    fn new(path: &str, kind: Kind, act: Act, error: &io::Error) -> Self {
        Self {
            path: path.to_owned(),
            kind,
            act,
            system: error.to_string(),
        }
    }

    /// The first sentence: what happened to which file.
    pub fn headline(&self) -> String {
        self.headline_for(&self.path)
    }

    /// The first sentence in a pane whose title and file line already name the file: it says
    /// `this note`, so the path shows once.
    pub fn pane_headline(&self) -> String {
        match self.kind {
            Kind::Exists => "This note already exists.".into(),
            _ => self.headline_for("this note"),
        }
    }

    fn headline_for(&self, path: &str) -> String {
        let verb = self.act.verb();
        match self.kind {
            Kind::NotText => format!("Splat cannot read {path} as text."),
            Kind::ReadDenied => format!("Splat has no permission to read {path}."),
            Kind::WriteDenied => format!("Splat has no permission to {verb} {path}."),
            Kind::ReadOnly => format!("The disk is read-only, so Splat cannot {verb} {path}."),
            Kind::Gone => format!("Splat cannot find {path}."),
            Kind::Exists => format!("{path} already exists."),
            Kind::DiskFull => format!("The disk is full, so Splat cannot {verb} {path}."),
            Kind::Busy => format!("Another program is using {path}, so Splat cannot {verb} it."),
            Kind::CannotRead => format!("Splat cannot open {path}."),
            Kind::CannotWrite => format!("Splat cannot {verb} {path}."),
        }
    }

    /// The recovery's steps, and whether its last step is to try again. Such a step ends
    /// with the retry (`…, then try again.`), so the pane can name its Try again choice there
    /// instead of saying it twice.
    fn steps(&self) -> (&'static str, bool) {
        match self.kind {
            Kind::NotText => (
                "Splat reads notes as UTF-8 text. Open the file in a text editor and save it as \
                 UTF-8 text, or restore it from a backup.",
                false,
            ),
            Kind::ReadDenied => ("Give your user account permission to read the file.", false),
            Kind::WriteDenied => (
                "Give your user account permission to change the file and its folder.",
                false,
            ),
            Kind::ReadOnly => (
                "Make the disk writable, or move the campaign to a disk you can write to.",
                false,
            ),
            Kind::Gone => ("It was moved or deleted outside Splat.", false),
            Kind::Exists => ("Choose another name.", false),
            Kind::DiskFull => ("Free some space on the disk", true),
            Kind::Busy => ("Close the other program", true),
            Kind::CannotRead | Kind::CannotWrite => {
                ("Check that the disk that holds it is connected", true)
            }
        }
    }

    /// Whether the kind has no plain cause of its own, so the system's words follow in brackets.
    fn unknown(&self) -> bool {
        matches!(self.kind, Kind::CannotRead | Kind::CannotWrite)
    }

    /// How the DM recovers. Splat has not changed the file. An unknown kind ends with the
    /// system's words in brackets.
    pub fn recovery(&self) -> String {
        let steps = match self.steps() {
            (steps, true) => format!("{steps}, then try again."),
            (steps, false) => steps.to_owned(),
        };
        self.with_system(steps)
    }

    /// The recovery in a pane that offers Try again: the retry is named once, as that choice.
    pub fn recovery_with_try_again(&self) -> String {
        let steps = match self.steps() {
            (steps, true) => format!("{steps}, then choose Try again."),
            (steps, false) => format!("{steps} Then choose Try again."),
        };
        self.with_system(steps)
    }

    fn with_system(&self, steps: String) -> String {
        match (self.unknown(), system_said(&self.system)) {
            (true, Some(said)) => format!("{steps} {said}"),
            _ => steps,
        }
    }

    /// The short cause on a list row.
    pub fn cause(&self) -> &'static str {
        match self.kind {
            Kind::NotText => "Not a text file",
            Kind::ReadDenied => "No permission to read",
            Kind::WriteDenied => match self.act {
                Act::Read | Act::Save => "No permission to save",
                Act::Delete => "No permission to delete",
                Act::MakeFolder => "No permission to make the folder",
            },
            Kind::ReadOnly => "Disk is read-only",
            Kind::Gone => "File not found",
            Kind::Exists => "File already exists",
            Kind::DiskFull => "Disk is full",
            Kind::Busy => "File is in use",
            Kind::CannotRead => "File cannot be opened",
            Kind::CannotWrite => match self.act {
                Act::Read | Act::Save => "File cannot be saved",
                Act::Delete => "File cannot be deleted",
                Act::MakeFolder => "Folder cannot be made",
            },
        }
    }

    /// The whole fault in one message, where there is no room for Technical details.
    pub fn message(&self) -> String {
        format!("{} {}", self.headline(), self.recovery())
    }
}

/// A failed read of the file at `path`, as one message that names it: for `map_err`.
pub fn on_read(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::read(&path.display().to_string(), &error).message()
}

/// A failed write of the file at `path` (or of its folder), as one message that names it.
pub fn on_write(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::write(&path.display().to_string(), &error).message()
}

/// A folder at `path` that the system did not make, as one message that names it.
pub fn on_make_folder(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::make_folder(&path.display().to_string(), &error).message()
}

fn write_kind(error: &io::Error) -> Kind {
    match error.kind() {
        io::ErrorKind::ReadOnlyFilesystem => Kind::ReadOnly,
        io::ErrorKind::PermissionDenied => Kind::WriteDenied,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Kind::DiskFull,
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Kind::Gone,
        io::ErrorKind::AlreadyExists => Kind::Exists,
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Kind::Busy,
        _ => Kind::CannotWrite,
    }
}

/// A program (a recorder, a transcriber) that the system did not start, or that stopped with a
/// system error: `Codex did not start. Splat cannot find the program.`
pub fn program_fault(what: &str, error: &io::Error) -> String {
    let cause = match error.kind() {
        io::ErrorKind::NotFound => "Splat cannot find the program. Check that it is installed.",
        io::ErrorKind::PermissionDenied => {
            "Splat has no permission to run it. Give your user account permission to run the program."
        }
        _ => {
            let said = system_said(&error.to_string()).unwrap_or_default();
            return format!("{what}. Try again. {said}").trim_end().to_owned();
        }
    };
    format!("{what}. {cause}")
}

/// The system's own words, for the end of a message: `(The system said: Input/output error.)`.
/// The error number (`os error 5`) is dropped. `None` when no words are left.
pub fn system_said(system: &str) -> Option<String> {
    let words = strip_error_number(system);
    let words = words.trim().trim_end_matches('.');
    if words.is_empty() {
        return None;
    }
    let mut chars = words.chars();
    let first: String = chars.next()?.to_uppercase().collect();
    Some(format!("(The system said: {first}{}.)", chars.as_str()))
}

/// `Permission denied (os error 13)` without ` (os error 13)`.
fn strip_error_number(words: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut rest = words;
    let mut changed = false;
    while let Some(at) = rest.find(" (os error ") {
        let after = &rest[at + " (os error ".len()..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(')') {
            out.push_str(&rest[..at]);
            rest = &after[digits + 1..];
            changed = true;
        } else {
            out.push_str(&rest[..at + 1]);
            rest = &rest[at + 1..];
        }
    }
    if !changed {
        return Cow::Borrowed(words);
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Words that will be shown to the DM, with each system error in them (`Permission denied (os
/// error 13)`) turned into its plain cause. The words around it are kept. This is the net under
/// every message made from outside words: a caller that forgot its `FileFault` still shows no
/// error number.
pub fn plain_system_words(words: &str) -> Cow<'_, str> {
    let Some(at) = words.find(" (os error ") else {
        return Cow::Borrowed(words);
    };
    let after = &words[at + " (os error ".len()..];
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    let Ok(code) = digits.parse::<i32>() else {
        return Cow::Borrowed(words);
    };
    if !after[digits.len()..].starts_with(')') {
        return Cow::Borrowed(words);
    }
    // The system's words start after the last `: `, `. ` or `(` before the number.
    let head = &words[..at];
    let start = [": ", ". ", "("]
        .iter()
        .filter_map(|mark| head.rfind(mark).map(|found| found + mark.len()))
        .max()
        .unwrap_or(0);
    let cause = cause(&io::Error::from_raw_os_error(code));
    let tail = &after[digits.len() + 1..];
    let tail = tail.strip_prefix('.').unwrap_or(tail);
    let joined = format!("{}{cause}{tail}", &words[..start]);
    Cow::Owned(plain_system_words(&joined).into_owned())
}

/// The plain cause of a system error, with no file: `Splat has no permission to do this.`
pub fn cause(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "Splat has no permission to do this.".to_owned(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            "The file or folder is not there.".to_owned()
        }
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "The disk is full.".to_owned(),
        io::ErrorKind::ReadOnlyFilesystem => "The disk is read-only.".to_owned(),
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => {
            "Another program is using the file.".to_owned()
        }
        io::ErrorKind::InvalidData => "The file is not UTF-8 text.".to_owned(),
        io::ErrorKind::AlreadyExists => "The file already exists.".to_owned(),
        _ => match system_said(&error.to_string()) {
            Some(said) => format!("The system refused it. {said}"),
            None => "The system refused it.".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pane_names_try_again_once() {
        let error = io::Error::new(io::ErrorKind::Interrupted, "raw");
        let fault = FileFault::read("Notes/Broken.md", &error);
        assert_eq!(fault.kind, Kind::CannotRead);
        assert_eq!(
            fault.recovery_with_try_again(),
            "Check that the disk that holds it is connected, then choose Try again. \
             (The system said: Raw.)",
            "pane-cannot-read"
        );
        assert_eq!(
            fault.recovery(),
            "Check that the disk that holds it is connected, then try again. \
             (The system said: Raw.)"
        );
        let not_text = FileFault::read(
            "Notes/Broken.md",
            &io::Error::new(io::ErrorKind::InvalidData, "raw"),
        );
        assert_eq!(
            not_text.recovery_with_try_again(),
            "Splat reads notes as UTF-8 text. Open the file in a text editor and save it as \
             UTF-8 text, or restore it from a backup. Then choose Try again.",
            "pane-not-text"
        );
    }

    /// Each kind of system error, through each act, becomes its plain words: the file is
    /// named, a recovery follows, and no error number shows. An unknown kind keeps the system's
    /// words, after the plain ones, in brackets.
    #[test]
    fn every_kind_names_its_file_and_a_recovery() {
        // Read-only storage has its own words; it is not a permission the DM's account lacks.
        let read_only = FileFault::write(
            "NPCs/Rook.md",
            &io::Error::new(io::ErrorKind::ReadOnlyFilesystem, "raw"),
        );
        assert_eq!(
            read_only.message(),
            "The disk is read-only, so Splat cannot save NPCs/Rook.md. Make the disk writable, \
             or move the campaign to a disk you can write to."
        );
        let cases = [
            (
                io::ErrorKind::InvalidData,
                Act::Read,
                Kind::NotText,
                "as text",
            ),
            (
                io::ErrorKind::PermissionDenied,
                Act::Read,
                Kind::ReadDenied,
                "no permission to read",
            ),
            (
                io::ErrorKind::NotFound,
                Act::Read,
                Kind::Gone,
                "cannot find",
            ),
            (
                io::ErrorKind::NotADirectory,
                Act::Read,
                Kind::Gone,
                "cannot find",
            ),
            (
                io::ErrorKind::ResourceBusy,
                Act::Read,
                Kind::Busy,
                "Another program",
            ),
            (
                io::ErrorKind::Interrupted,
                Act::Read,
                Kind::CannotRead,
                "cannot open",
            ),
            (
                io::ErrorKind::PermissionDenied,
                Act::Save,
                Kind::WriteDenied,
                "no permission to save",
            ),
            (
                io::ErrorKind::ReadOnlyFilesystem,
                Act::Save,
                Kind::ReadOnly,
                "read-only",
            ),
            (
                io::ErrorKind::StorageFull,
                Act::Save,
                Kind::DiskFull,
                "disk is full",
            ),
            (
                io::ErrorKind::QuotaExceeded,
                Act::Save,
                Kind::DiskFull,
                "disk is full",
            ),
            (
                io::ErrorKind::AlreadyExists,
                Act::Save,
                Kind::Exists,
                "already exists",
            ),
            (
                io::ErrorKind::NotFound,
                Act::Save,
                Kind::Gone,
                "cannot find",
            ),
            (
                io::ErrorKind::ExecutableFileBusy,
                Act::Save,
                Kind::Busy,
                "Another program",
            ),
            (
                io::ErrorKind::Interrupted,
                Act::Save,
                Kind::CannotWrite,
                "cannot save",
            ),
            (
                io::ErrorKind::PermissionDenied,
                Act::Delete,
                Kind::WriteDenied,
                "no permission to delete",
            ),
            (
                io::ErrorKind::Interrupted,
                Act::Delete,
                Kind::CannotWrite,
                "cannot delete",
            ),
            (
                io::ErrorKind::PermissionDenied,
                Act::MakeFolder,
                Kind::WriteDenied,
                "no permission to make the folder",
            ),
            (
                io::ErrorKind::StorageFull,
                Act::MakeFolder,
                Kind::DiskFull,
                "cannot make the folder",
            ),
        ];
        for (kind, act, expected, words) in cases {
            let error = io::Error::new(kind, "raw system words (os error 99)");
            let fault = match act {
                Act::Read => FileFault::read("NPCs/Rook.md", &error),
                Act::Save => FileFault::write("NPCs/Rook.md", &error),
                Act::Delete => FileFault::delete("NPCs/Rook.md", &error),
                Act::MakeFolder => FileFault::make_folder("NPCs/Rook.md", &error),
            };
            assert_eq!(fault.kind, expected, "{kind:?} {act:?}");
            let message = fault.message();
            assert!(message.contains("NPCs/Rook.md"), "names-file: {message}");
            assert!(message.contains(words), "words {words:?}: {message}");
            assert!(!message.contains("os error"), "no-number: {message}");
            assert_eq!(
                message.contains("(The system said: Raw system words.)"),
                fault.unknown(),
                "system-words-only-when-unknown: {message}"
            );
            if fault.unknown() {
                assert!(message.ends_with("words.)"), "system-words-last: {message}");
            }
            assert!(!fault.recovery().is_empty());
            let pane = fault.recovery_with_try_again();
            assert_eq!(
                pane.to_lowercase().matches("try again").count(),
                1,
                "pane-one-retry: {pane}"
            );
            assert_eq!(fault.system, "raw system words (os error 99)");
        }
    }

    /// The net under outside words: an error number never shows, the words around it stay,
    /// and a program's fault says what did not start.
    #[test]
    fn system_words_become_plain_words() {
        let denied = io::Error::from_raw_os_error(13).to_string();
        assert!(denied.contains("os error 13"), "{denied}");
        let cases = [
            (
                format!("Could not create run folder: {denied}"),
                "Could not create run folder: Splat has no permission to do this.".to_owned(),
            ),
            (
                format!("Codex stopped. {denied}. Try again."),
                "Codex stopped. Splat has no permission to do this. Try again.".to_owned(),
            ),
            (
                format!("Notes/Rook.md: {}", io::Error::from_raw_os_error(2)),
                "Notes/Rook.md: The file or folder is not there.".to_owned(),
            ),
            (
                format!(
                    "A: {} B: {}",
                    io::Error::from_raw_os_error(28),
                    io::Error::from_raw_os_error(30)
                ),
                "A: The disk is full. B: The disk is read-only.".to_owned(),
            ),
            ("No number here.".to_owned(), "No number here.".to_owned()),
        ];
        for (words, plain) in cases {
            assert_eq!(plain_system_words(&words), plain, "{words}");
        }
        let other = io::Error::from_raw_os_error(5);
        let cause = cause(&other);
        assert!(
            cause.starts_with("The system refused it. (The system said: "),
            "{cause}"
        );
        assert!(!cause.contains("os error"), "{cause}");

        let missing = io::Error::new(io::ErrorKind::NotFound, "raw (os error 2)");
        assert_eq!(
            program_fault("Codex did not start", &missing),
            "Codex did not start. Splat cannot find the program. Check that it is installed."
        );
        let broken = io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe (os error 32)");
        assert_eq!(
            program_fault("Codex stopped", &broken),
            "Codex stopped. Try again. (The system said: Broken pipe.)"
        );
    }
}
