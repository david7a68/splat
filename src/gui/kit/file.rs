//! A file can disappear between drawing its link and pressing it. Keep the path until the
//! press, so a URL never stands in for a check that the file is still there.
use super::Link;
use crate::design::outcome::{EDIT_IN_OBSIDIAN, SHOW_FILE, file_url, obsidian_url};
use gpui::ElementId;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = splat, no_json)]
pub enum OpenFile {
    Show(PathBuf),
    Edit(PathBuf),
}

impl OpenFile {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Show(path) | Self::Edit(path) => path,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Show(_) => SHOW_FILE,
            Self::Edit(_) => EDIT_IN_OBSIDIAN,
        }
    }

    pub fn footer_link(self, id: impl Into<ElementId>, shown: &str) -> Link {
        let name = format!("{}: {shown}", self.label());
        self.link(id).small().name(name)
    }

    pub fn link(self, id: impl Into<ElementId>) -> Link {
        Link::new(id, self.label())
            .hint(self.path().display().to_string())
            .on_click(move |_, window, cx| window.dispatch_action(Box::new(self.clone()), cx))
    }

    pub(crate) fn url(&self) -> Result<String, &'static str> {
        let path = self.path();
        let cannot_check = "Splat cannot check this file.";
        if !path.is_absolute() {
            return Err(cannot_check);
        }
        match path.metadata() {
            Ok(info) if info.is_file() => match self {
                Self::Show(_) => file_url(path).ok_or(cannot_check),
                Self::Edit(_) => Ok(obsidian_url(path)),
            },
            Ok(_) => Err("This path no longer points to a file."),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err("This file is no longer there.")
            }
            Err(_) => Err(cannot_check),
        }
    }
}
