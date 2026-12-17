//! A World note's read and write in plain words. The words themselves have one owner,
//! `splat_content::file_fault`, which every crate uses. Nothing here changes the file.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use crate::persistence::Campaign;
use splat_content::file_fault::shown;
use std::{io, path::Path};

pub use splat_content::file_fault::{Act, FileFault, Kind};

/// A note's text, or a message that names the file in plain words.
pub fn read_note(root: &Path, relative: &str) -> Result<String, String> {
    let path = crate::library::note_path(root, relative)?;
    std::fs::read_to_string(path).map_err(|error| FileFault::read(relative, &error).message())
}

/// Read a file named by [`super::indexed_path`]. Only the campaign’s current
/// session folder can supply a note outside the campaign.
pub fn read_indexed_note(campaign: &Campaign, path: &str) -> Result<String, String> {
    let file = Path::new(path);
    if !file.is_absolute() {
        return read_note(&campaign.path, path);
    }
    let folder = crate::session_notes::folder(campaign)?;
    let relative = file
        .strip_prefix(&folder)
        .ok()
        .and_then(Path::to_str)
        .ok_or_else(|| format!("{} is outside the current session folder.", shown(file)))?;
    read_note(&folder, relative)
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
}
