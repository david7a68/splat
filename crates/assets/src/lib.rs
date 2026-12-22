//! The files that the app carries, apart from the code that reads them.
use include_dir::{Dir, include_dir};

// The built-in folders, without the files the app never reads (`APP_FOLDERS` in build.rs).
pub static SRD: Dir<'_> = include_dir!("$OUT_DIR/srd-5.2.1");
pub static DEFINITIONS: Dir<'_> = include_dir!("$OUT_DIR/dnd2024-definitions");

macro_rules! file {
    ($path:literal) => {
        include_bytes!(concat!("../../../", $path))
    };
}

/// Only the source checks read these, so the app’s executable does not hold them.
pub static SRD_CHECK_FILES: [(&str, &[u8]); 2] = [
    ("source.txt", file!("builtin/srd-5.2.1/source.txt")),
    (
        "transcription_patches.json",
        file!("builtin/srd-5.2.1/transcription_patches.json"),
    ),
];

pub static FONTS: [&[u8]; 15] = [
    file!("assets/fonts/IBMPlexSans-Regular.ttf"),
    file!("assets/fonts/IBMPlexSans-Medium.ttf"),
    file!("assets/fonts/IBMPlexSans-SemiBold.ttf"),
    file!("assets/fonts/IBMPlexSans-Bold.ttf"),
    file!("assets/fonts/SourceSerif4-Regular.ttf"),
    file!("assets/fonts/SourceSerif4-It.ttf"),
    file!("assets/fonts/SourceSerif4-Semibold.ttf"),
    file!("assets/fonts/SourceSerif4-SemiboldIt.ttf"),
    file!("assets/fonts/SourceSerif4Subhead-Semibold.ttf"),
    file!("assets/fonts/SourceSerif4SmText-Regular.ttf"),
    file!("assets/fonts/SourceSerif4SmText-It.ttf"),
    file!("assets/fonts/SourceSerif4SmText-Semibold.ttf"),
    file!("assets/fonts/SourceSerif4SmText-SemiboldIt.ttf"),
    file!("assets/fonts/Phosphor-Regular.ttf"),
    file!("assets/fonts/Hack-Regular.ttf"),
];

/// A report that build.rs compressed.
fn report(bytes: &[u8]) -> String {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(bytes)
        .read_to_string(&mut text)
        .expect("report compressed from bundled UTF-8");
    text
}

pub fn coverage() -> String {
    report(include_bytes!(concat!(env!("OUT_DIR"), "/coverage.json")))
}

pub fn contracts() -> String {
    report(include_bytes!(concat!(env!("OUT_DIR"), "/contracts.json")))
}
