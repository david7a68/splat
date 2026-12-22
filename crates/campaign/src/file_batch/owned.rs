//! The files with no words of a person, which Splat writes without a check.
use crate::changes::Side;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const NOTE_PATHS: &str = ".splat-session-paths.json";
pub const SHEET_FOLDER: &str = "Characters/D&D Beyond";

#[derive(Clone, Copy, Debug)]
pub enum Owned<'a> {
    NotePaths { sessions: &'a Path },
    RecordingState { recording: &'a Path },
    PathRecord { campaign: &'a Path, sheet: Uuid },
}

impl Owned<'_> {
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
    let temp = super::staged(&path, bytes)?;
    temp.persist(&path).map_err(|e| e.error)?;
    super::counted(&path, Side::Unknown, Side::Bytes(bytes));
    let _ = super::sync_folder(parent);
    Ok(())
}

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
