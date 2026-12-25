#![allow(
    clippy::disallowed_methods,
    reason = "a build script writes only into Cargo's OUT_DIR"
)]
use std::path::Path;
use std::{env, fs, io::Write};

/// The folders that the app carries, without the files that it does not read or reads from a
/// report.
const FOLDERS: [(&str, &str); 2] = [("srd-5.2.1", "source.txt"), ("dnd2024-definitions", REPORT)];
const REPORT: &str = "coverage.json";

fn main() {
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let (builtin, out) = (Path::new("../../builtin"), Path::new(&out));
    println!("cargo:rerun-if-changed=../../assets/fonts");
    for (folder, left_out) in FOLDERS {
        // A new note is a new member of its folder, which no file of the last build names.
        println!("cargo:rerun-if-changed=../../builtin/{folder}");
        let copy_to = out.join(folder);
        if copy_to.exists() {
            fs::remove_dir_all(&copy_to).expect("OUT_DIR is writable");
        }
        copy(&builtin.join(folder), &copy_to, left_out);
    }
    let text = fs::read(builtin.join("dnd2024-definitions").join(REPORT));
    let file = fs::File::create(out.join(REPORT)).expect("OUT_DIR is writable");
    let mut report = flate2::write::DeflateEncoder::new(file, flate2::Compression::best());
    let text = compact(&text.expect("built-in JSON is readable"));
    report.write_all(&text).expect("OUT_DIR is writable");
}

fn copy(from: &Path, to: &Path, left_out: &str) {
    fs::create_dir_all(to).expect("OUT_DIR is writable");
    for item in fs::read_dir(from).expect("built-in folder is readable") {
        let item = item.expect("built-in folder is readable").path();
        let name = item.file_name().expect("an item has a name");
        if item.is_dir() {
            copy(&item, &to.join(name), "");
        } else {
            // A restored folder can keep its old time, so Cargo must miss a deleted file by name.
            println!("cargo:rerun-if-changed={}", item.display());
            if name != left_out {
                fs::copy(&item, to.join(name)).expect("OUT_DIR is writable");
            }
        }
    }
}

/// JSON without its layout: the app reads it byte by byte at its start.
fn compact(text: &[u8]) -> Vec<u8> {
    let (mut quoted, mut escaped) = (false, false);
    let kept = text.iter().copied().filter(|&byte| {
        let space = !quoted && byte.is_ascii_whitespace();
        quoted ^= byte == b'"' && !escaped;
        escaped = byte == b'\\' && !escaped;
        !space
    });
    kept.collect()
}
