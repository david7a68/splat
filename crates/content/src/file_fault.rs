use std::{borrow::Cow, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NotText,
    ReadDenied,
    WriteDenied,
    ReadOnly,
    Gone,
    FolderIsFile,
    Exists,
    DiskFull,
    Busy,
    EndsEarly,
    CannotRead,
    CannotWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Read,
    Save,
    Delete,
    Trash,
    MakeFolder,
}

impl Act {
    fn on(self, object: &str) -> String {
        match self {
            Self::Read => format!("read {object}"),
            Self::Save => format!("save {object}"),
            Self::Delete => format!("delete {object}"),
            Self::Trash => format!("move {object} to the Trash"),
            Self::MakeFolder => format!("make the folder {object}"),
        }
    }
}

#[derive(Debug)]
pub struct Failed {
    pub act: Act,
    pub error: io::Error,
}

impl Failed {
    pub fn new(act: Act) -> impl Fn(io::Error) -> Self {
        move |error| Self { act, error }
    }

    pub fn fault(&self, path: impl AsRef<Path>) -> FileFault {
        FileFault::of(self.act, path, &self.error)
    }
}

pub fn shown(path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    if path.has_root() {
        return path.file_name().map_or_else(
            || "the folder".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
    }
    path.to_string_lossy().into_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFault {
    pub path: String,
    pub kind: Kind,
    pub act: Act,
    pub system: String,
}

impl FileFault {
    pub fn of(act: Act, path: impl AsRef<Path>, error: &io::Error) -> Self {
        let kind = match (act, error.kind()) {
            (_, io::ErrorKind::NotADirectory) => Kind::FolderIsFile,
            (_, io::ErrorKind::NotFound) => Kind::Gone,
            (_, io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy) => Kind::Busy,
            (_, io::ErrorKind::UnexpectedEof) => Kind::EndsEarly,
            (Act::Read, io::ErrorKind::InvalidData) => Kind::NotText,
            (Act::Read, io::ErrorKind::PermissionDenied) => Kind::ReadDenied,
            (Act::Read, _) => Kind::CannotRead,
            (_, io::ErrorKind::ReadOnlyFilesystem) => Kind::ReadOnly,
            (_, io::ErrorKind::PermissionDenied) => Kind::WriteDenied,
            (_, io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => Kind::DiskFull,
            (_, io::ErrorKind::AlreadyExists) => Kind::Exists,
            _ => Kind::CannotWrite,
        };
        Self {
            path: shown(path),
            kind,
            act,
            system: error.to_string(),
        }
    }

    pub fn read(path: impl AsRef<Path>, error: &io::Error) -> Self {
        Self::of(Act::Read, path, error)
    }

    pub fn write(path: impl AsRef<Path>, error: &io::Error) -> Self {
        Self::of(Act::Save, path, error)
    }

    pub fn delete(path: impl AsRef<Path>, error: &io::Error) -> Self {
        Self::of(Act::Delete, path, error)
    }

    pub fn make_folder(path: impl AsRef<Path>, error: &io::Error) -> Self {
        Self::of(Act::MakeFolder, path, error)
    }

    pub fn headline(&self) -> String {
        self.headline_naming(&self.path)
    }

    pub fn pane_headline(&self) -> String {
        match self.kind {
            Kind::Exists => "This note already exists.".into(),
            _ => self.headline_naming("this note"),
        }
    }

    pub fn headline_naming(&self, path: &str) -> String {
        let act = |object: &str| self.act.on(object);
        match self.kind {
            Kind::NotText => format!("Splat cannot read {path} as text."),
            Kind::ReadDenied => format!("Splat has no permission to read {path}."),
            Kind::WriteDenied => format!("Splat has no permission to {}.", act(path)),
            Kind::ReadOnly => format!("The disk is read-only, so Splat cannot {}.", act(path)),
            Kind::Gone => format!("Splat cannot find {path}."),
            Kind::FolderIsFile => {
                format!(
                    "A folder in the path of {path} is a file, so Splat cannot {}.",
                    act("it")
                )
            }
            Kind::Exists => format!("{path} already exists."),
            Kind::DiskFull => format!("The disk is full, so Splat cannot {}.", act(path)),
            Kind::Busy => format!(
                "Another program is using {path}, so Splat cannot {}.",
                act("it")
            ),
            Kind::EndsEarly => format!("{path} ends early, so Splat cannot {}.", act("it")),
            Kind::CannotRead => format!("Splat cannot open {path}."),
            Kind::CannotWrite => format!("Splat cannot {}.", act(path)),
        }
    }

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
            Kind::FolderIsFile => (
                "Rename or move the file that stands where the folder should be",
                true,
            ),
            Kind::Exists => ("Choose another name.", false),
            Kind::DiskFull => ("Free some space on the disk", true),
            Kind::Busy => ("Close the other program", true),
            Kind::EndsEarly => (
                "It may still be syncing, or it was cut off. Wait for the sync",
                true,
            ),
            Kind::CannotRead | Kind::CannotWrite => {
                ("Check that the disk that holds it is connected", true)
            }
        }
    }

    fn unknown(&self) -> bool {
        matches!(self.kind, Kind::CannotRead | Kind::CannotWrite)
    }

    pub fn recovery(&self) -> String {
        let steps = match self.steps() {
            (steps, true) => format!("{steps}, then try again."),
            (steps, false) => steps.to_owned(),
        };
        self.with_system(steps)
    }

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

    pub fn cause(&self) -> &'static str {
        match self.kind {
            Kind::NotText => "Not a text file",
            Kind::ReadDenied => "No permission to read",
            Kind::WriteDenied => match self.act {
                Act::Read | Act::Save => "No permission to save",
                Act::Delete => "No permission to delete",
                Act::Trash => "No permission to move to the Trash",
                Act::MakeFolder => "No permission to make the folder",
            },
            Kind::ReadOnly => "Disk is read-only",
            Kind::Gone => "File not found",
            Kind::FolderIsFile => "A folder in its path is a file",
            Kind::Exists => "File already exists",
            Kind::DiskFull => "Disk is full",
            Kind::Busy => "File is in use",
            Kind::EndsEarly => "File ends early",
            Kind::CannotRead => "File cannot be opened",
            Kind::CannotWrite => match self.act {
                Act::Read | Act::Save => "File cannot be saved",
                Act::Delete => "File cannot be deleted",
                Act::Trash => "File cannot be moved to the Trash",
                Act::MakeFolder => "Folder cannot be made",
            },
        }
    }

    pub fn message(&self) -> String {
        format!("{} {}", self.headline(), self.recovery())
    }
}

pub fn on_read(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::read(path, &error).message()
}

pub fn on_write(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::write(path, &error).message()
}

pub fn on_make_folder(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::make_folder(path, &error).message()
}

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

pub fn cause(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "Splat has no permission to do this.".to_owned(),
        io::ErrorKind::NotFound => "The file or folder is not there.".to_owned(),
        io::ErrorKind::NotADirectory => "A folder in its path is a file.".to_owned(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "The disk is full.".to_owned(),
        io::ErrorKind::ReadOnlyFilesystem => "The disk is read-only.".to_owned(),
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => {
            "Another program is using the file.".to_owned()
        }
        io::ErrorKind::UnexpectedEof => "The file ends early.".to_owned(),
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
                Kind::FolderIsFile,
                "A folder in the path of NPCs/Rook.md is a file, so Splat cannot read it.",
            ),
            (
                io::ErrorKind::NotADirectory,
                Act::Save,
                Kind::FolderIsFile,
                "is a file, so Splat cannot save it. Rename or move the file",
            ),
            (
                io::ErrorKind::UnexpectedEof,
                Act::Read,
                Kind::EndsEarly,
                "NPCs/Rook.md ends early",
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
                Act::Trash,
                Kind::WriteDenied,
                "no permission to move NPCs/Rook.md to the Trash.",
            ),
            (
                io::ErrorKind::ResourceBusy,
                Act::Trash,
                Kind::Busy,
                "so Splat cannot move it to the Trash.",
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
                Act::Trash => FileFault::of(Act::Trash, "NPCs/Rook.md", &error),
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
            let pane = fault.recovery_with_try_again();
            assert_eq!(
                pane.to_lowercase().matches("try again").count(),
                1,
                "pane-one-retry: {pane}"
            );
            assert_eq!(fault.system, "raw system words (os error 99)");
        }
    }

    #[test]
    fn faults_name_the_file_not_the_computer_path() {
        let denied = io::Error::from_raw_os_error(13);
        let absolute = Path::new("/home/dm/Campaigns/Emberfall/Sessions/2026-11-01 21-00.wav");
        for words in [
            on_read(absolute)(io::Error::from_raw_os_error(13)),
            on_write(absolute)(io::Error::from_raw_os_error(13)),
            on_make_folder(absolute)(io::Error::from_raw_os_error(13)),
            FileFault::read(absolute.display().to_string(), &denied).message(),
            Failed::new(Act::Delete)(io::Error::from_raw_os_error(13))
                .fault(absolute)
                .message(),
        ] {
            assert!(
                words.contains("2026-11-01 21-00.wav"),
                "names-file: {words}"
            );
            // `ShownPath` keeps the struct's field clean; this checks each finished message,
            // which also holds the system's words and the recovery.
            assert!(!words.contains("/home/dm"), "no-computer-path: {words}");
            assert!(!words.contains("os error"), "no-number: {words}");
        }
        assert_eq!(shown("Sessions/Timeline.md"), "Sessions/Timeline.md");
        assert_eq!(shown(absolute), "2026-11-01 21-00.wav");
        let removed = Failed::new(Act::Delete)(denied).fault("Groups/Wolves.md");
        assert_eq!(
            removed.headline(),
            "Splat has no permission to delete Groups/Wolves.md.",
            "the-failed-act"
        );

        let other = io::Error::from_raw_os_error(5);
        let cause = cause(&other);
        assert!(
            cause.starts_with("The system refused it. (The system said: "),
            "{cause}"
        );
        assert!(!cause.contains("os error"), "{cause}");
        assert_eq!(
            super::cause(&io::Error::from_raw_os_error(20)),
            "A folder in its path is a file."
        );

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
