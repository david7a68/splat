use crate::content::links::with_edits;
use std::{io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NotText,
    ReadDenied,
    WriteDenied,
    FileReadOnly,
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
    /// Put the old words in the history before they go.
    Keep,
}

impl Act {
    fn on(self, object: &str) -> String {
        match self {
            Self::Read => format!("read {object}"),
            Self::Save => format!("save {object}"),
            Self::Delete => format!("delete {object}"),
            Self::Trash => format!("move {object} to the Trash"),
            Self::MakeFolder => format!("make the folder {object}"),
            Self::Keep => format!("keep earlier versions in {object}"),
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

/// What a read gave, or nothing when there is no file.
pub fn if_there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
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

    pub fn read_only(act: Act, path: impl AsRef<Path>) -> Self {
        Self {
            path: shown(path),
            kind: Kind::FileReadOnly,
            act,
            system: String::new(),
        }
    }

    pub fn make_folder(path: impl AsRef<Path>, error: &io::Error) -> Self {
        Self::of(Act::MakeFolder, path, error)
    }

    pub fn headline(&self) -> String {
        self.headline_naming(&self.path)
    }

    pub fn headline_naming(&self, path: &str) -> String {
        let act = |object: &str| self.act.on(object);
        match self.kind {
            Kind::NotText => format!("Splat cannot read {path} as text."),
            Kind::ReadDenied => format!("Splat has no permission to read {path}."),
            Kind::WriteDenied => format!("Splat has no permission to {}.", act(path)),
            Kind::FileReadOnly => format!("{path} is read only."),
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
            Kind::ReadDenied => ("Give your user account permission to read it.", false),
            Kind::WriteDenied => (
                "Give your user account permission to change the file and its folder.",
                false,
            ),
            Kind::FileReadOnly => ("Make the file writable", true),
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
                Act::Keep => "No permission to keep earlier versions",
            },
            Kind::FileReadOnly => "File is read only",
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
                Act::Keep => "Earlier versions cannot be kept",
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
    let words = crate::content::stat_blocks::capital(words);
    Some(format!("(The system said: {words}.)"))
}

fn strip_error_number(words: &str) -> String {
    let numbers = words.match_indices(" (os error ").filter_map(|(at, open)| {
        let after = words[at + open.len()..].trim_start_matches(|c: char| c.is_ascii_digit());
        let end = words.len() - after.len();
        (end > at + open.len() && after.starts_with(')')).then(|| (at..end + 1, String::new()))
    });
    with_edits(words, &numbers.collect::<Vec<_>>())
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
    fn faults_name_the_file_and_give_a_repair() {
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::InvalidData,
            io::ErrorKind::NotFound,
            io::ErrorKind::StorageFull,
            io::ErrorKind::AlreadyExists,
            io::ErrorKind::Other,
        ] {
            let error = io::Error::from(kind);
            for fault in [
                FileFault::read("Hero.md", &error),
                FileFault::write("Hero.md", &error),
            ] {
                assert!(fault.headline().contains("Hero.md"));
                assert!(!fault.recovery().is_empty());
                assert_eq!(
                    fault.recovery_with_try_again().matches("Try again").count(),
                    1
                );
            }
        }
    }
}
