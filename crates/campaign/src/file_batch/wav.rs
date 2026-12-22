//! The lengths in the header of a recording that ended in a crash.
use crate::changes::Side;
use splat_content::file_fault::{on_read, on_write, shown};
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lengths {
    pub riff: u32,
    pub data_at: u64,
    pub data: u32,
}

#[allow(
    clippy::disallowed_methods,
    reason = "the one write in place: the lengths of a WAV header, through the handle that measured the file"
)]
pub fn repair_lengths<T>(
    path: &Path,
    measure: impl FnOnce(&mut fs::File) -> Result<(T, Option<Lengths>), String>,
) -> Result<T, String> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(on_write(path))?;
    let reading = on_read(path);
    let saving = on_write(path);
    let len = |file: &fs::File| file.metadata().map(|meta| meta.len());
    let measured = len(&file).map_err(&reading)?;
    let (value, lengths) = measure(&mut file)?;
    #[cfg(test)]
    super::tests::before_move(path);
    let Some(lengths) = lengths else {
        return Ok(value);
    };
    if lengths.data_at < 12 || lengths.data_at + 4 > measured {
        return Err(format!(
            "{}: the measured header does not fit the file. Nothing was written.",
            shown(path)
        ));
    }
    if len(&file).map_err(&reading)? != measured {
        return Err(format!(
            "{} changed while Splat measured it. Nothing was written.",
            shown(path)
        ));
    }
    for (at, bytes) in [(4, lengths.riff), (lengths.data_at, lengths.data)] {
        file.seek(SeekFrom::Start(at))
            .and_then(|_| file.write_all(&bytes.to_le_bytes()))
            .map_err(&saving)?;
    }
    file.sync_all().map_err(&saving)?;
    super::counted(path, Side::Unknown, Side::Unknown);
    Ok(value)
}
