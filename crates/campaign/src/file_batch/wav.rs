//! The one write in place: the two lengths of a recording's WAV header. A recorder that stops
//! hard leaves them wrong; Splat measures the file and puts the true lengths there. The lengths are
//! Splat's own record of the rest of a file Splat made, never a person's words.
//!
//! The file is opened once. The measure reads it through a view that cannot write
//! ([`Measured`]), and the lengths go through the same handle, only while the file still has the
//! length it had when measured. A file that a sync puts at the path after the open is another
//! file: the handle still holds the measured one, so the lengths never reach it.
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

/// The true lengths of a WAV file, as a measure found them: the RIFF chunk's length (at byte 4)
/// and the data chunk's length (at `data_at`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lengths {
    pub riff: u32,
    pub data_at: u64,
    pub data: u32,
}

/// The file being measured, to read only.
pub struct Measured<'a>(&'a mut fs::File);

impl Read for Measured<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Seek for Measured<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}

/// Measures the WAV file at `path` with `measure`, and writes the lengths it gives (`None`: the
/// header is right, nothing is written) into the file it measured. `T`: what the measure gives
/// back. A length outside the header's places (`data_at` before byte 12, or past the file's end)
/// is refused.
#[allow(
    clippy::disallowed_methods,
    reason = "the one write in place: the lengths of a WAV header, through the handle that measured the file"
)]
pub fn repair_lengths<T>(
    path: &Path,
    measure: impl FnOnce(&mut Measured<'_>) -> Result<(T, Option<Lengths>), String>,
) -> Result<T, String> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(splat_content::file_fault::on_write(path))?;
    let reading = splat_content::file_fault::on_read(path);
    let saving = splat_content::file_fault::on_write(path);
    let len = |file: &fs::File| file.metadata().map(|meta| meta.len());
    let measured = len(&file).map_err(&reading)?;
    let (value, lengths) = measure(&mut Measured(&mut file))?;
    #[cfg(test)]
    super::tests::at(super::tests::Moment::BeforeMove, path);
    let Some(lengths) = lengths else {
        return Ok(value);
    };
    if lengths.data_at < 12 || lengths.data_at + 4 > measured {
        return Err(format!(
            "{}: the measured header does not fit the file. Nothing was written.",
            splat_content::file_fault::shown(path)
        ));
    }
    if len(&file).map_err(&reading)? != measured {
        return Err(format!(
            "{} changed while Splat measured it. Nothing was written.",
            splat_content::file_fault::shown(path)
        ));
    }
    for (at, bytes) in [(4, lengths.riff), (lengths.data_at, lengths.data)] {
        file.seek(SeekFrom::Start(at))
            .and_then(|_| file.write_all(&bytes.to_le_bytes()))
            .map_err(&saving)?;
    }
    file.sync_all().map_err(&saving)?;
    super::counted(
        path,
        crate::changes::Side::Unknown,
        crate::changes::Side::Unknown,
    );
    Ok(value)
}
