use std::io::Write;
use std::path::Path;

fn main() {
    // include_dir embeds files at compile time. Track directory membership too,
    // so a newly converted note is included without requiring a clean build.
    for (folder, _) in APP_FOLDERS {
        println!("cargo:rerun-if-changed=../../builtin/{folder}");
    }
    println!("cargo:rerun-if-changed=../../assets/fonts");
    compact_json(
        "../../builtin/dnd2024-definitions/contracts.json",
        "contracts.deflate",
    );
    compact_json(
        "../../builtin/dnd2024-definitions/coverage.json",
        "coverage.deflate",
    );
    for (folder, left_out) in APP_FOLDERS {
        mirror(folder, left_out);
    }
}

/// The built-in folders the app embeds, each with the files the app never reads. The source
/// checks read `source.txt` and `transcription_patches.json` through their own statics, and the
/// app reads the compressed reports above in place of the JSON files.
const APP_FOLDERS: [(&str, &[&str]); 3] = [
    ("srd-5.2.1", &["source.txt", "transcription_patches.json"]),
    ("dnd2024-definitions", &["contracts.json", "coverage.json"]),
    ("dnd2024-mechanics", &["generated/coverage.json"]),
];

/// Copy `builtin/<folder>` to `OUT_DIR/<folder>` without the files in `left_out`, for
/// `include_dir!` to embed.
#[allow(
    clippy::disallowed_methods,
    reason = "a build script reads the repository and writes only into Cargo's OUT_DIR"
)]
fn mirror(folder: &str, left_out: &[&str]) {
    fn copy(from: &Path, to: &Path, relative: &Path, left_out: &[&str]) {
        std::fs::create_dir_all(to).expect("OUT_DIR is writable");
        for item in std::fs::read_dir(from).expect("built-in folder is readable") {
            let item = item.expect("built-in folder is readable");
            let relative = relative.join(item.file_name());
            let target = to.join(item.file_name());
            if item.file_type().expect("built-in file type").is_dir() {
                copy(&item.path(), &target, &relative, left_out);
            } else if !left_out.iter().any(|path| relative == Path::new(path)) {
                std::fs::copy(item.path(), target).expect("OUT_DIR is writable");
            }
        }
    }
    let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join(folder);
    if out.exists() {
        std::fs::remove_dir_all(&out).expect("OUT_DIR is writable");
    }
    copy(
        &Path::new("../../builtin").join(folder),
        &out,
        Path::new(""),
        left_out,
    );
}

/// Embed a copy of a large JSON file without the layout whitespace. Startup reads it
/// byte by byte, and most of the pretty-printed file is indentation.
#[allow(
    clippy::disallowed_methods,
    reason = "a build script writes only into Cargo's OUT_DIR"
)]
fn compact_json(source: &str, name: &str) {
    let text = std::fs::read(source).expect("built-in JSON is readable");
    let mut out = Vec::with_capacity(text.len());
    let (mut quoted, mut escaped) = (false, false);
    for byte in text {
        if quoted {
            out.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else if !matches!(byte, b' ' | b'\n' | b'\r' | b'\t') {
            quoted = byte == b'"';
            out.push(byte);
        }
    }
    let target =
        std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join(name);
    let file = std::fs::File::create(target).expect("OUT_DIR is writable");
    let mut compressed = flate2::write::DeflateEncoder::new(file, flate2::Compression::best());
    compressed.write_all(&out).expect("write bundled report");
    compressed.finish().expect("finish bundled report");
}
