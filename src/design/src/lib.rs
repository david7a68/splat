//! The design system's plain parts (tokens, messages, kept results, the save row), the frame
//! clock and the state context, shared by every crate of the app.
#[path = "../mod.rs"]
pub mod design;
#[path = "../../frame_clock.rs"]
pub mod frame_clock;
#[path = "../../state_context.rs"]
pub mod state_context;

pub use design::{fact, layout, outcome, text_draft};

#[doc(hidden)]
pub mod ownership {
    pub use crate::design::components::ResultOrder;
    pub use crate::design::memo::{Changed, Key, Measure, Memo, Memos, Revised, Revision};
    pub use crate::design::results::*;
    pub use crate::design::save_row::{
        Diagnosis, DraftOrigin, DraftState, Primary, SaveWeight, SaveWord,
    };
}

#[cfg(test)]
fn workspace() -> &'static std::path::Path {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root")
}

/// Read the Rust sources below each workspace folder for the source checks.
#[cfg(test)]
fn rust_sources(folders: &[&str], mut visit: impl FnMut(&str, &str)) {
    fn walk(folder: &std::path::Path, visit: &mut impl FnMut(&str, &str)) {
        for entry in std::fs::read_dir(folder).expect("read source folder") {
            let path = entry.expect("source entry").path();
            if path.is_dir() {
                walk(&path, visit);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = path
                    .strip_prefix(workspace())
                    .expect("workspace source")
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&path).expect("read source file");
                visit(&name, &text);
            }
        }
    }
    for folder in folders {
        walk(&workspace().join(folder), &mut visit);
    }
}
