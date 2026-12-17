//! A generated character note and the personal notes kept on every refresh.
use sha2::{Digest, Sha256};

pub const MARKER: &str = "\n<!-- splat-generated-sha256:";
pub const PERSONAL_NOTES: &str =
    "\n## Personal notes\n\nThis section is kept when the sheet refreshes.\n";

/// A note's generated words and personal notes, and whether its checksum holds. A note with no
/// readable checksum is all generated words, with the first personal notes.
pub struct Parts<'a> {
    pub generated: &'a str,
    pub notes: &'a str,
    pub intact: bool,
}
pub fn parts(text: &str) -> Parts<'_> {
    if let Some((generated, tail)) = text.rsplit_once(MARKER)
        && let Some((hash, notes)) = tail.split_once(" -->\n")
    {
        return Parts {
            generated,
            notes,
            intact: hash == checksum(generated),
        };
    }
    Parts {
        generated: text,
        notes: PERSONAL_NOTES,
        intact: false,
    }
}

pub fn checksum(generated: &str) -> String {
    format!("{:x}", Sha256::digest(generated.as_bytes()))
}
pub fn stamped(generated: &str, notes: &str) -> String {
    format!("{generated}{MARKER}{} -->\n{notes}", checksum(generated))
}
