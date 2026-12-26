//! Layout decisions that several pages share.
use super::XS;

/// The folder alone tells two notes apart when the picker already shows the file name.
pub fn picker_folder<'a>(path: &'a str, name: &str) -> Option<&'a str> {
    let (folder, file) = path.rsplit_once('/')?;
    let stem = file.strip_suffix(".md").unwrap_or(file);
    stem.eq_ignore_ascii_case(name.trim()).then_some(folder)
}

/// A folder is enough when the file matches the name. Otherwise keep the file too.
pub fn label_with_file(name: &str, path: &str) -> String {
    let extra = picker_folder(path, name).unwrap_or(path);
    format!("{name} · {extra}")
}

/// The space between two actions on a title line.
pub const ACTION_GAP: f32 = XS;

/// An unsaved draft that keeps an Encounters editor open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    Group,
    Encounter,
    Creature,
}

impl Unsaved {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Group => "Save or discard this group first.",
            Self::Encounter => "Save or discard the open encounter first.",
            Self::Creature => "Save or discard the changes to this creature first.",
        }
    }
}
