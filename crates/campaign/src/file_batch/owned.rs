//! The files in a campaign folder that hold no words of a person. They are written whole (a
//! temporary file, then a rename) with no compare, because a person's words cannot be in them and
//! Splat makes each of them again. Every other file in a campaign folder is written through
//! [`super::write`] with the bytes Splat read.
//!
//! The list is short on purpose, and it is the only way to such a write: only [`Owned`] names a
//! file here, and each kind makes its own path, so no caller can point an owned write at a note.
use crate::changes::Side;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// The note-paths index of a session folder: session ids and the paths of their notes.
pub const NOTE_PATHS: &str = ".splat-session-paths.json";
/// The folder of the D&D Beyond sheets' notes, which holds their hidden path records.
pub const SHEET_FOLDER: &str = "Characters/D&D Beyond";

/// A file that Splat makes and no person writes words in. Each line says why no words of the DM
/// can be there, and how Splat makes the file again.
#[derive(Clone, Copy, Debug)]
pub enum Owned<'a> {
    /// `.splat-session-paths.json` in a session folder: ids and paths, no words. A scan of the
    /// session notes makes it again (`remember_notes`).
    NotePaths { sessions: &'a Path },
    /// `<recording>.state.txt`: why a recording's processing or recording stopped, in Splat's own
    /// words. The next stop or failure writes it again; a new run removes it.
    RecordingState { recording: &'a Path },
    /// `Characters/D&D Beyond/.splat-path-<sheet>`: a hidden file with the path of a sheet's note,
    /// no words. The next save of the sheet writes it again.
    PathRecord { campaign: &'a Path, sheet: Uuid },
}

impl Owned<'_> {
    /// The file's path.
    pub fn path(&self) -> PathBuf {
        match *self {
            Self::NotePaths { sessions } => sessions.join(NOTE_PATHS),
            Self::RecordingState { recording } => recording.with_extension("state.txt"),
            Self::PathRecord { campaign, sheet } => campaign
                .join(SHEET_FOLDER)
                .join(format!(".splat-path-{sheet}")),
        }
    }
}

/// Puts `bytes` at the file's path, whole, over what is there: a temporary file beside it,
/// synced, then a rename, then a sync of its folder. Its folder is made when it is missing.
#[allow(
    clippy::disallowed_methods,
    reason = "the one unconditional write: only a file on the list above, which holds no words of a person"
)]
pub fn write(file: Owned<'_>, bytes: &[u8]) -> io::Result<()> {
    let path = file.path();
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent folder."))?;
    fs::create_dir_all(parent)?;
    let mut temp = super::swap_name().tempfile_in(parent)?;
    temp.write_all(bytes)
        .and_then(|()| temp.as_file().sync_all())?;
    temp.persist(&path).map_err(|e| e.error)?;
    super::counted(&path, Side::Unknown, Side::Bytes(bytes));
    let _ = super::sync_folder(parent);
    Ok(())
}

/// Removes the file, with no compare. A file that is not there is no fault.
#[allow(
    clippy::disallowed_methods,
    reason = "the one unconditional remove: only a file on the list above, which holds no words of a person"
)]
pub fn remove(file: Owned<'_>) -> io::Result<()> {
    let path = file.path();
    match fs::remove_file(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(()) => {
            super::counted(&path, Side::Unknown, Side::Absent);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each kind makes its own path, so an owned write cannot reach a note.
    #[test]
    fn each_owned_file_has_its_own_path() {
        let campaign = Path::new("/c");
        let recording = Path::new("/c/Sessions/Recordings/2026-01-01 20-00.wav");
        assert_eq!(
            Owned::NotePaths {
                sessions: Path::new("/c/Sessions")
            }
            .path(),
            Path::new("/c/Sessions/.splat-session-paths.json")
        );
        assert_eq!(
            Owned::RecordingState { recording }.path(),
            Path::new("/c/Sessions/Recordings/2026-01-01 20-00.state.txt")
        );
        assert_eq!(
            Owned::PathRecord {
                campaign,
                sheet: Uuid::from_u128(7)
            }
            .path(),
            Path::new("/c/Characters/D&D Beyond/.splat-path-00000000-0000-0000-0000-000000000007")
        );
        let dir = tempfile::tempdir().unwrap();
        let file = Owned::PathRecord {
            campaign: dir.path(),
            sheet: Uuid::from_u128(7),
        };
        write(file, b"one").unwrap();
        write(file, b"two").unwrap();
        assert_eq!(fs::read(file.path()).unwrap(), b"two");
        remove(file).unwrap();
        remove(file).unwrap();
        assert!(!file.path().exists());
    }
}
