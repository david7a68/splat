//! Read-only bundled bytes, separate from the code that parses or displays them.
use include_dir::{Dir, include_dir};

// The built-in folders, without the files the app never reads (`APP_FOLDERS` in build.rs).
pub static SRD: Dir<'_> = include_dir!("$OUT_DIR/srd-5.2.1");
pub static DEFINITIONS: Dir<'_> = include_dir!("$OUT_DIR/dnd2024-definitions");
pub static MECHANICS: Dir<'_> = include_dir!("$OUT_DIR/dnd2024-mechanics");

/// The SRD files only the source checks read. The app never links those checks, so these bytes
/// stay out of its executable.
pub static SRD_CHECK_FILES: [(&str, &[u8]); 2] = [
    (
        "source.txt",
        include_bytes!("../../../builtin/srd-5.2.1/source.txt"),
    ),
    (
        "transcription_patches.json",
        include_bytes!("../../../builtin/srd-5.2.1/transcription_patches.json"),
    ),
];

pub static FONTS: [(&str, &[u8]); 13] = [
    (
        "plex-regular",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf"),
    ),
    (
        "plex-medium",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Medium.ttf"),
    ),
    (
        "plex-semibold",
        include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    ),
    (
        "plex-bold",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Bold.ttf"),
    ),
    (
        "serif-regular",
        include_bytes!("../../../assets/fonts/SourceSerif4-Regular.ttf"),
    ),
    (
        "serif-italic",
        include_bytes!("../../../assets/fonts/SourceSerif4-It.ttf"),
    ),
    (
        "serif-semibold",
        include_bytes!("../../../assets/fonts/SourceSerif4-Semibold.ttf"),
    ),
    (
        "serif-semibold-italic",
        include_bytes!("../../../assets/fonts/SourceSerif4-SemiboldIt.ttf"),
    ),
    (
        "serif-title",
        include_bytes!("../../../assets/fonts/SourceSerif4Subhead-Semibold.ttf"),
    ),
    (
        "serif-small",
        include_bytes!("../../../assets/fonts/SourceSerif4SmText-Regular.ttf"),
    ),
    (
        "serif-small-italic",
        include_bytes!("../../../assets/fonts/SourceSerif4SmText-It.ttf"),
    ),
    (
        "serif-small-strong",
        include_bytes!("../../../assets/fonts/SourceSerif4SmText-Semibold.ttf"),
    ),
    (
        "serif-small-strong-italic",
        include_bytes!("../../../assets/fonts/SourceSerif4SmText-SemiboldIt.ttf"),
    ),
];

/// Phosphor Regular icons (MIT, `assets/fonts/Phosphor-MIT.txt`), for the GPUI UI's `gui::icons`.
pub static PHOSPHOR: &[u8] = include_bytes!("../../../assets/fonts/Phosphor-Regular.ttf");

/// Hack Regular (MIT and Bitstream Vera, `assets/fonts/Hack-MIT.txt`): the monospace font for the
/// GPUI UI's code and source text, so it reads the same on every computer.
pub static MONO: &[u8] = include_bytes!("../../../assets/fonts/Hack-Regular.ttf");

/// Expand a build-time report for its reader. The full text can be released after parsing.
fn report(bytes: &[u8]) -> String {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(bytes)
        .read_to_string(&mut text)
        .expect("report compressed from bundled UTF-8");
    text
}

pub fn coverage() -> String {
    report(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/coverage.deflate"
    )))
}

pub fn contracts() -> String {
    report(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/contracts.deflate"
    )))
}
