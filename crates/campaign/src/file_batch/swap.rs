//! The conditional write: swap the new file in, look at the file that came out, and swap back
//! when it is not the one Splat read.
use super::{Act, Refusal, Seen, Staged, Written, compare_then_move, swap_name};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{fs, io, path::Path};

#[allow(
    clippy::disallowed_methods,
    reason = "the no-clobber rename of the moves of this module"
)]
pub(super) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[allow(
    clippy::disallowed_methods,
    reason = "the swap: only this module moves a file it checks"
)]
fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE).map_err(Into::into)
}

#[allow(
    clippy::disallowed_methods,
    reason = "the displaced file goes only after its compare said it holds what Splat read"
)]
pub(super) fn take(
    path: &Path,
    expected: Seen<'_>,
    staged: Staged<'_>,
    into: Option<&Path>,
) -> Written<Vec<u8>> {
    #[cfg(test)]
    super::tests::before_move(path);
    let (act, moved) = match (&staged, into) {
        (Some((temp, _)), _) => (Act::Save, exchange(temp, path).map(|()| temp.to_path_buf())),
        (None, Some(into)) => (Act::Trash, rename_new(path, into).map(|()| into.to_owned())),
        (None, None) => {
            let folder = path.parent().unwrap_or(Path::new("."));
            let mut aside = swap_name();
            aside.disable_cleanup(true);
            let moved = aside.make_in(folder, |aside| rename_new(path, aside));
            (Act::Delete, moved.map(|aside| aside.path().to_owned()))
        }
    };
    let aside = match moved {
        Ok(aside) => aside,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Written::Refused(Refusal::Unreadable(error));
        }
        Err(error)
            if into.is_none()
                && matches!(
                    error.raw_os_error(),
                    Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
                ) =>
        {
            return compare_then_move(path, expected, staged, into);
        }
        Err(error) => return Written::Refused(Refusal::io(act, error)),
    };
    let written = staged.map(|(mut temp, bytes)| {
        temp.disable_cleanup(true);
        bytes
    });
    let refusal = match expected.check(&aside) {
        Ok(held) => {
            if into.is_none() {
                let _ = fs::remove_file(&aside);
            }
            return Written::Done(held);
        }
        Err(refusal) => refusal,
    };
    // Another program wrote the file in this moment: its version goes back.
    let back = match written.map(|bytes| (bytes, exchange(&aside, path))) {
        Some((bytes, Ok(()))) if fs::read(&aside).is_ok_and(|held| held == bytes) => {
            fs::remove_file(&aside)
        }
        Some((_, Ok(()))) => keep_beside(path, &aside),
        Some((_, Err(error))) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => restore(path, &aside),
    };
    match back {
        Ok(()) => Written::Refused(refusal),
        Err(error) => Written::NotRestored { kept: aside, error },
    }
}

fn restore(path: &Path, aside: &Path) -> io::Result<()> {
    match rename_new(aside, path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => keep_beside(path, aside),
        done => done,
    }
}

/// A third version took the name: `Note (kept a1b2c3).md` holds the second.
fn keep_beside(path: &Path, aside: &Path) -> io::Result<()> {
    let part = |part: Option<&std::ffi::OsStr>| {
        part.map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let suffix = match part(path.extension()) {
        none if none.is_empty() => ")".to_owned(),
        extension => format!(").{extension}"),
    };
    let stem = part(path.file_stem());
    let stem = &stem[..stem.floor_char_boundary(225usize.saturating_sub(suffix.len()))];
    let folder = path.parent().unwrap_or(Path::new("."));
    tempfile::Builder::new()
        .prefix(&format!("{stem} (kept "))
        .suffix(&suffix)
        .disable_cleanup(true)
        .make_in(folder, |kept| rename_new(aside, kept))
        .map(drop)
}
