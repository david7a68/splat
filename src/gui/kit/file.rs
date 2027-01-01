use super::{Link, message::MessageAction};
use crate::gui::theme::S;
use gpui::{ElementId, SharedString, prelude::*};
use std::path::{Path, PathBuf};

pub const EDIT_IN_OBSIDIAN: &str = "Edit in Obsidian";
pub const SHOW_FILE: &str = "Show file";
pub const OPEN_FOLDER: &str = "Open folder";
pub const EARLIER: &str = "Earlier versions";

/// Obsidian reads each byte outside this set as `%XX`.
pub fn obsidian_url(path: &Path) -> String {
    let path = path.to_string_lossy();
    let encoded = path.bytes().map(|byte| match byte {
        b'-' | b'.' | b'_' | b'~' | b'/' => (byte as char).to_string(),
        byte if byte.is_ascii_alphanumeric() => (byte as char).to_string(),
        byte => format!("%{byte:02X}"),
    });
    format!("obsidian://open?path={}", encoded.collect::<String>())
}

/// By the platform's rules: a Windows drive is a path, never a host. A relative path has none.
pub fn file_url(path: &Path) -> Option<String> {
    url::Url::from_file_path(path).ok().map(String::from)
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = splat, no_json)]
pub enum OpenFile {
    Show(PathBuf),
    Edit(PathBuf),
    Folder(PathBuf),
    /// What Splat replaced in this file. It opens in Settings.
    Earlier(PathBuf),
}

impl OpenFile {
    pub fn path(&self) -> &Path {
        match self {
            Self::Show(path) | Self::Edit(path) | Self::Folder(path) | Self::Earlier(path) => path,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Show(_) => SHOW_FILE,
            Self::Edit(_) => EDIT_IN_OBSIDIAN,
            Self::Folder(_) => OPEN_FOLDER,
            Self::Earlier(_) => EARLIER,
        }
    }

    pub fn footer_link(self, id: impl Into<ElementId>, shown: &str) -> Link {
        let name = format!("{}: {shown}", self.label());
        self.link(id).small().name(name)
    }

    /// The words that name the file, then its link. A message can have it beside its actions.
    pub fn named_link(self, id: impl Into<ElementId>, shown: String) -> NamedLink {
        let link = self.footer_link(id, &shown);
        NamedLink { shown, link }
    }

    pub fn link(self, id: impl Into<ElementId>) -> Link {
        Link::new(id, self.label())
            .hint(self.path().display().to_string())
            .on_click(move |_, window, cx| window.dispatch_action(Box::new(self.clone()), cx))
    }

    /// Both ways to a file, after the words about it.
    pub fn links(id: &str, path: &Path) -> [Link; 2] {
        let shown = path.file_name().unwrap_or_default().to_string_lossy();
        [Self::Edit(path.to_owned()), Self::Show(path.to_owned())].map(|file| {
            let id = SharedString::from(format!("{id}-{}", file.label()));
            file.footer_link(ElementId::Name(id), &shown)
        })
    }

    /// The menu of a row keeps these together, after its link.
    pub fn commands<V: 'static>(path: PathBuf) -> [super::RowCommand<V>; 3] {
        [
            Self::Edit(path.clone()),
            Self::Show(path.clone()),
            Self::Earlier(path),
        ]
        .map(|file| {
            super::RowCommand::menu(file.label(), move |_, window, cx| {
                window.dispatch_action(Box::new(file.clone()), cx)
            })
            .at(super::key_list::Place::File)
        })
    }

    pub fn menu_item(self) -> super::MenuItem {
        super::MenuItem::new(self.label())
            .on_click(move |_, window, cx| window.dispatch_action(Box::new(self.clone()), cx))
    }

    pub fn url(&self) -> Result<String, String> {
        let path = self.path();
        if !path.is_absolute() {
            return Err("This path is incomplete. Check the folder and file name.".to_owned());
        }
        let kind = match self {
            Self::Folder(_) => "folder",
            Self::Show(_) | Self::Edit(_) | Self::Earlier(_) => "file",
        };
        match path.metadata() {
            Ok(info) if info.is_dir() == (kind == "folder") => match self {
                Self::Edit(_) => Ok(obsidian_url(path)),
                Self::Show(_) | Self::Folder(_) | Self::Earlier(_) => {
                    file_url(path).ok_or_else(|| {
                        "Splat cannot open this path. Check the folder and file name.".to_owned()
                    })
                }
            },
            Ok(_) => Err(format!("This path no longer points to a {kind}.")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(format!("This {kind} is no longer there."))
            }
            Err(error) => Err(splat_content::file_fault::on_read(path)(error)),
        }
    }
}

#[derive(IntoElement)]
pub struct NamedLink {
    shown: String,
    link: Link,
}

impl MessageAction for NamedLink {}

impl RenderOnce for NamedLink {
    fn render(self, _: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let name = super::secondary_text(self.shown).min_w_0();
        super::wrapping_row().gap_x(S).child(name).child(self.link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_opens_the_right_file() {
        let odd = Path::new("/vault/A & B/#é%?.md");
        assert_eq!(
            obsidian_url(odd),
            "obsidian://open?path=/vault/A%20%26%20B/%23%C3%A9%25%3F.md"
        );
        assert_eq!(
            file_url(odd).as_deref(),
            Some("file:///vault/A%20&%20B/%23%C3%A9%25%3F.md")
        );
        assert_eq!(file_url(Path::new("vault/a.md")), None);
    }
}
