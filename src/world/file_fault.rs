//! Plain words for a note file that the system will not read or write.
//!
//! The DM reads what happened to which file and how to recover it. The system's own words
//! (`stream did not contain valid UTF-8`, `Permission denied (os error 13)`) go only to
//! Technical details. Nothing here changes the file.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use std::{io, path::Path};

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
    CannotRead,
    CannotWrite,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFault {
    /// The file as the DM knows it: a path relative to the campaign, or a folder.
    pub path: String,
    pub kind: Kind,
    /// The system's words, for Technical details only.
    pub system: String,
}

impl FileFault {
    /// A failed read of `path`.
    pub fn read(path: &str, error: &io::Error) -> Self {
        let kind = match error.kind() {
            io::ErrorKind::InvalidData => Kind::NotText,
            io::ErrorKind::PermissionDenied => Kind::ReadDenied,
            io::ErrorKind::NotFound => Kind::Gone,
            _ => Kind::CannotRead,
        };
        Self::new(path, kind, error)
    }

    /// A failed write of `path`, or of the folder that holds it.
    pub fn write(path: &str, error: &io::Error) -> Self {
        let kind = match error.kind() {
            io::ErrorKind::ReadOnlyFilesystem => Kind::ReadOnly,
            io::ErrorKind::PermissionDenied => Kind::WriteDenied,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Kind::DiskFull,
            io::ErrorKind::NotFound => Kind::Gone,
            io::ErrorKind::AlreadyExists => Kind::Exists,
            _ => Kind::CannotWrite,
        };
        Self::new(path, kind, error)
    }

    fn new(path: &str, kind: Kind, error: &io::Error) -> Self {
        Self {
            path: path.to_owned(),
            kind,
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
        match self.kind {
            Kind::NotText => format!("Splat cannot read {path} as text."),
            Kind::ReadDenied => format!("Splat has no permission to read {path}."),
            Kind::WriteDenied => format!("Splat has no permission to save {path}."),
            Kind::ReadOnly => format!("The disk is read-only, so Splat cannot save {path}."),
            Kind::Gone => format!("Splat cannot find {path}."),
            Kind::Exists => format!("{path} already exists."),
            Kind::DiskFull => format!("The disk is full, so Splat cannot save {path}."),
            Kind::CannotRead => format!("Splat cannot open {path}."),
            Kind::CannotWrite => format!("Splat cannot save {path}."),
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
            Kind::CannotRead | Kind::CannotWrite => {
                ("Check that the disk that holds it is connected", true)
            }
        }
    }

    /// How the DM recovers. Splat has not changed the file.
    pub fn recovery(&self) -> String {
        match self.steps() {
            (steps, true) => format!("{steps}, then try again."),
            (steps, false) => steps.to_owned(),
        }
    }

    /// The recovery in a pane that offers Try again: the retry is named once, as that choice.
    pub fn recovery_with_try_again(&self) -> String {
        match self.steps() {
            (steps, true) => format!("{steps}, then choose Try again."),
            (steps, false) => format!("{steps} Then choose Try again."),
        }
    }

    /// The short cause on a list row.
    pub fn cause(&self) -> &'static str {
        match self.kind {
            Kind::NotText => "Not a text file",
            Kind::ReadDenied => "No permission to read",
            Kind::WriteDenied => "No permission to save",
            Kind::ReadOnly => "Disk is read-only",
            Kind::Gone => "File not found",
            Kind::Exists => "File already exists",
            Kind::DiskFull => "Disk is full",
            Kind::CannotRead => "File cannot be opened",
            Kind::CannotWrite => "File cannot be saved",
        }
    }

    /// The whole fault in one message, where there is no room for Technical details.
    pub fn message(&self) -> String {
        format!("{} {}", self.headline(), self.recovery())
    }
}

/// A note's text, or a message that names the file in plain words.
pub fn read_note(root: &Path, relative: &str) -> Result<String, String> {
    let path = crate::library::note_path(root, relative)?;
    std::fs::read_to_string(path).map_err(|error| FileFault::read(relative, &error).message())
}

/// A failed write, as one message that names the file.
pub fn write_error(relative: &str) -> impl Fn(io::Error) -> String + '_ {
    move |error| FileFault::write(relative, &error).message()
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    #[test]
    fn iter18_d_kinds_come_from_the_error_kind_and_hide_system_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Broken.md");
        std::fs::write(&path, [0xff, 0xfe, b'\n']).unwrap();
        let error = std::fs::read_to_string(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let fault = FileFault::read("Notes/Broken.md", &error);
        assert_eq!(fault.kind, Kind::NotText, "AD2-kind");
        assert_eq!(
            fault.headline(),
            "Splat cannot read Notes/Broken.md as text.",
            "AD2-headline"
        );
        // Round 24 FG6: in its own pane the file is named by the title and file line already.
        assert_eq!(
            fault.pane_headline(),
            "Splat cannot read this note as text.",
            "iter-24-FG6-pane-headline"
        );
        assert_eq!(fault.cause(), "Not a text file", "AD2-cause");
        assert!(fault.system.contains("UTF-8"), "AD2-system-kept");
        for words in [fault.message(), fault.cause().to_owned()] {
            assert!(
                !words.contains(&fault.system),
                "AD2-no-system-words: {words}"
            );
            assert!(!words.contains("stream"), "AD2-no-stream: {words}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe, b'\n']);
    }

    /// Whether this user can be refused by file permissions (root is not).
    #[cfg(unix)]
    fn permissions_hold(dir: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let probe = dir.join("probe");
        std::fs::create_dir(&probe).unwrap();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o555)).unwrap();
        let held = std::fs::write(probe.join("x"), "x").is_err();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).unwrap();
        held
    }

    #[cfg(unix)]
    #[test]
    fn iter18_d_world_reads_and_saves_name_the_file_not_the_system() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        if !permissions_hold(dir.path()) {
            return;
        }
        let folder = dir.path().join("NPCs");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("Rook.md");
        let before = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: world\nsplat_name: Rook\n---\n";
        std::fs::write(&file, before).unwrap();
        assert_eq!(read_note(dir.path(), "NPCs/Rook.md").unwrap(), before);

        // A save the folder refuses: the note's own path and the recovery, never `os error`.
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let saved = crate::test_support::write_note_fixture(
            dir.path(),
            "NPCs/Rook.md",
            Some(before),
            &before.replace("Rook", "Rook Ambry"),
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = saved.expect_err("the folder refuses the save");
        assert!(
            error.starts_with("Splat has no permission to save NPCs/Rook.md."),
            "write-denied: {error}"
        );
        assert!(!error.contains("os error"), "write-raw: {error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

        // A read the file refuses.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        let read = read_note(dir.path(), "NPCs/Rook.md");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let error = read.unwrap_err();
        assert!(
            error.starts_with("Splat has no permission to read NPCs/Rook.md."),
            "read-denied: {error}"
        );
        assert!(!error.contains("os error"), "read-raw: {error}");

        // Text that is not UTF-8.
        std::fs::write(&file, [0xff, 0xfe]).unwrap();
        let error = read_note(dir.path(), "NPCs/Rook.md").unwrap_err();
        assert!(
            error.starts_with("Splat cannot read NPCs/Rook.md as text."),
            "{error}"
        );
        assert!(!error.contains("stream"), "{error}");
        assert_eq!(std::fs::read(&file).unwrap(), [0xff, 0xfe]);

        // A campaign folder that is gone.
        let gone = dir.path().join("Gone");
        let error = read_note(&gone, "NPCs/Rook.md").unwrap_err();
        assert!(error.starts_with("Splat cannot find "), "{error}");
        assert!(!error.contains("os error"), "{error}");
    }

    #[test]
    fn iter18_d_the_pane_names_try_again_once() {
        let error = io::Error::new(io::ErrorKind::Interrupted, "raw");
        let fault = FileFault::read("Notes/Broken.md", &error);
        assert_eq!(fault.kind, Kind::CannotRead);
        assert_eq!(
            fault.recovery_with_try_again(),
            "Check that the disk that holds it is connected, then choose Try again.",
            "pane-cannot-read"
        );
        assert_eq!(
            fault.recovery(),
            "Check that the disk that holds it is connected, then try again."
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
    fn iter18_d_every_kind_names_its_file_and_a_recovery() {
        // Round 30 B7d (review F3 of PR 416): read-only storage has its own words; it is not a
        // permission the DM's account lacks.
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
            (io::ErrorKind::InvalidData, true, Kind::NotText),
            (io::ErrorKind::PermissionDenied, true, Kind::ReadDenied),
            (io::ErrorKind::NotFound, true, Kind::Gone),
            (io::ErrorKind::Interrupted, true, Kind::CannotRead),
            (io::ErrorKind::PermissionDenied, false, Kind::WriteDenied),
            (io::ErrorKind::ReadOnlyFilesystem, false, Kind::ReadOnly),
            (io::ErrorKind::StorageFull, false, Kind::DiskFull),
            (io::ErrorKind::AlreadyExists, false, Kind::Exists),
            (io::ErrorKind::NotFound, false, Kind::Gone),
            (io::ErrorKind::Interrupted, false, Kind::CannotWrite),
        ];
        for (kind, read, expected) in cases {
            let error = io::Error::new(kind, "raw system words (os error 99)");
            let fault = if read {
                FileFault::read("NPCs/Rook.md", &error)
            } else {
                FileFault::write("NPCs/Rook.md", &error)
            };
            assert_eq!(fault.kind, expected, "{kind:?} read={read}");
            let message = fault.message();
            assert!(message.contains("NPCs/Rook.md"), "{message}");
            assert!(!message.contains("os error"), "{message}");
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
}
