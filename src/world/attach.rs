//! Images that the DM pastes or drops into a note: the place, the free name, the write and the Undo.
use super::file_fault::FileFault;
use splat::content::art::FORMATS;
use splat_campaign::file_batch as batch;
use std::collections::HashSet;
use std::io;
use std::path::{Component, Path, PathBuf};

fn vault_of(campaign_root: &Path) -> Option<&Path> {
    campaign_root
        .ancestors()
        .find(|folder| folder.join(".obsidian").is_dir())
}

pub(super) fn vault_prefix(campaign: &Path) -> Option<String> {
    let vault = vault_of(campaign)?;
    let inside = campaign.strip_prefix(vault).ok()?;
    (!inside.as_os_str().is_empty())
        .then(|| format!("/{}/", inside.to_string_lossy().replace('\\', "/")))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Setting {
    VaultRoot,
    BesideNote(PathBuf),
    Folder(PathBuf),
}

fn setting(vault: &Path) -> Setting {
    let text = std::fs::read_to_string(vault.join(".obsidian").join("app.json"));
    let value = text
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|json| {
            json.get("attachmentFolderPath")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        Setting::VaultRoot
    } else if value == "." {
        Setting::BesideNote(PathBuf::new())
    } else if let Some(under) = value.strip_prefix("./") {
        Setting::BesideNote(PathBuf::from(under))
    } else {
        Setting::Folder(PathBuf::from(value.trim_start_matches('/')))
    }
}

fn stays_under(relative: &Path) -> bool {
    relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
}

pub fn folder_for(
    campaign_root: &Path,
    note: &Path,
    owners: &splat::content::OtherCampaigns,
) -> PathBuf {
    let beside = note.parent().unwrap_or(campaign_root).to_path_buf();
    let Some(vault) = vault_of(campaign_root) else {
        return beside;
    };
    let wanted = match setting(vault) {
        Setting::VaultRoot => vault.to_path_buf(),
        Setting::BesideNote(under) if stays_under(&under) => beside.join(under),
        Setting::Folder(folder) if stays_under(&folder) => vault.join(folder),
        Setting::BesideNote(_) | Setting::Folder(_) => return beside,
    };
    if let Ok(relative) = wanted.strip_prefix(campaign_root)
        && !owners.contains(relative)
        && super::scan_reaches(campaign_root, &wanted)
    {
        wanted
    } else {
        beside
    }
}

pub fn vault_attachments(campaign_root: &Path) -> Option<PathBuf> {
    let vault = vault_of(campaign_root)?;
    let folder = match setting(vault) {
        Setting::VaultRoot => vault.to_path_buf(),
        Setting::Folder(folder) if stays_under(&folder) => vault.join(folder),
        Setting::BesideNote(_) | Setting::Folder(_) => return None,
    };
    (!folder.starts_with(campaign_root)).then_some(folder)
}

pub fn shown_extension(extension: &str) -> Option<String> {
    let extension = extension.to_lowercase();
    FORMATS.contains(&extension.as_str()).then_some(extension)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Tiff,
}

pub const HEAD: usize = 12;

impl Format {
    pub fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.starts_with(b"BM") {
            Some(Self::Bmp)
        } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
            Some(Self::Tiff)
        } else {
            None
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Png => "a PNG image",
            Self::Jpeg => "a JPEG image",
            Self::Webp => "a WebP image",
            Self::Gif => "a GIF image",
            Self::Bmp => "a BMP image",
            Self::Tiff => "a TIFF image",
        }
    }

    pub fn shown(self) -> Option<&'static str> {
        match self {
            Self::Png => Some("png"),
            Self::Jpeg => Some("jpg"),
            Self::Webp => Some("webp"),
            Self::Gif | Self::Bmp | Self::Tiff => None,
        }
    }

    fn named(self, extension: &str) -> bool {
        let extension = extension.to_lowercase();
        match self {
            Self::Png => extension == "png",
            Self::Jpeg => extension == "jpg" || extension == "jpeg",
            Self::Webp => extension == "webp",
            Self::Gif | Self::Bmp | Self::Tiff => false,
        }
    }
}

pub const SHOWN_FORMATS: &str = "Splat shows PNG, JPEG and WebP images.";

fn not_shown(subject: &str, format: Option<Format>) -> String {
    format!(
        "{SHOWN_FORMATS} {subject} is {}, so nothing was added.",
        format.map_or("not one of them", Format::words)
    )
}

pub fn pasted(bytes: &[u8]) -> Result<&'static str, String> {
    let format = Format::of(bytes);
    format
        .and_then(Format::shown)
        .ok_or_else(|| not_shown("This", format))
}

pub fn dropped(name: &str, head: &[u8]) -> Result<(), String> {
    let subject = format!("“{name}”");
    let format = Format::of(head);
    let Some(shown) = format.and_then(Format::shown) else {
        return Err(not_shown(&subject, format));
    };
    let extension = Path::new(name)
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    if format.is_some_and(|format| format.named(&extension)) {
        Ok(())
    } else {
        Err(format!(
            "{subject} is {}, but its name does not end in .{shown}, so nothing was added. Rename \
             it, then try again.",
            format.map_or("", Format::words)
        ))
    }
}

const LINK_MARKS: [char; 5] = ['|', '#', '^', '[', ']'];

pub fn embed_for(campaign_root: &Path, file: &Path) -> Result<String, String> {
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Ok(inside) = file.strip_prefix(campaign_root) else {
        return Err(format!(
            "“{name}” is outside the campaign folder, so Splat cannot embed it."
        ));
    };
    let parts: Option<Vec<&str>> = inside
        .components()
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect();
    let mut target = parts.map(|parts| parts.join("/")).unwrap_or_default();
    if !target.is_empty()
        && let Some(prefix) = vault_prefix(campaign_root)
    {
        target.insert_str(0, &prefix);
    }
    if let Some(mark) = target.chars().find(|c| LINK_MARKS.contains(c)) {
        return Err(format!(
            "“{target}” has a “{mark}” in its path, and a link ends there, so nothing was added. \
             Rename it, then try again."
        ));
    }
    let embed = format!("![[{target}]]");
    if target.is_empty()
        || target.trim() != target
        || super::first_image(&embed).as_deref() != Some(target.as_str())
    {
        return Err(format!(
            "An embed cannot name “{name}” exactly, so nothing was added. Rename it, then try \
             again."
        ));
    }
    Ok(embed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeImage {
    pub name: String,
    pub path: PathBuf,
    pub embed: String,
    print: batch::Print,
}

pub struct PreparedImage {
    file: batch::Creation,
    name: String,
    embed: String,
}

impl PreparedImage {
    pub fn publish(self) -> Result<MadeImage, String> {
        let (path, print) = self.file.publish().map_err(|fault| match fault.kind {
            super::file_fault::Kind::Exists => format!(
                "{} Add the image again so Splat can choose a free name.",
                fault.headline()
            ),
            _ => fault.message(),
        })?;
        Ok(MadeImage {
            name: self.name,
            path,
            embed: self.embed,
            print,
        })
    }
}

/// Choose a name in order, including earlier images of the same drop that are still waiting.
pub fn prepare(
    campaign_root: &Path,
    folder: &Path,
    stem: &str,
    extension: &str,
    bytes: &[u8],
    taken: &mut HashSet<PathBuf>,
) -> Result<PreparedImage, String> {
    let failed = |path: &Path, error: &io::Error| FileFault::write(path, error).message();
    let stem: String = stem
        .trim()
        .chars()
        .map(|c| if LINK_MARKS.contains(&c) { '-' } else { c })
        .collect();
    let stem = if stem.trim().is_empty() {
        "image".to_owned()
    } else {
        stem.trim().to_owned()
    };
    embed_for(campaign_root, &folder.join(format!("{stem}.{extension}")))?;
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, &error))?;
    for count in 0..1000 {
        let name = match count {
            0 => format!("{stem}.{extension}"),
            count => format!("{stem} {count}.{extension}"),
        };
        let path = folder.join(&name);
        if taken.contains(&path) || path.symlink_metadata().is_ok() {
            continue;
        }
        let embed = embed_for(campaign_root, &path)?;
        let file = batch::Creation::prepare(&path, bytes).map_err(|error| failed(&path, &error))?;
        taken.insert(path);
        return Ok(PreparedImage { file, name, embed });
    }
    Err(format!(
        "Splat found no free name for “{stem}.{extension}” in {}.",
        folder.display()
    ))
}

pub fn unmake(made: &MadeImage) -> Result<(), super::UnmakeError> {
    super::removed_creation(
        &made.path,
        batch::remove_untouched_creation(&made.path, &made.print),
    )
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use std::fs;

    fn save(
        campaign: &Path,
        folder: &Path,
        stem: &str,
        extension: &str,
        bytes: &[u8],
    ) -> Result<MadeImage, String> {
        let mut taken = HashSet::new();
        prepare(campaign, folder, stem, extension, bytes, &mut taken)?.publish()
    }

    fn app_json(vault: &Path, folder: Option<&str>) {
        fs::create_dir_all(vault.join(".obsidian")).unwrap();
        let text = match folder {
            Some(folder) => format!("{{\"attachmentFolderPath\": \"{folder}\"}}"),
            None => "{}".to_owned(),
        };
        fs::write(vault.join(".obsidian/app.json"), text).unwrap();
    }

    #[test]
    fn an_image_goes_where_obsidian_puts_it_while_splat_can_show_it() {
        let folder_for =
            |campaign: &Path, note: &Path| super::folder_for(campaign, note, &Default::default());
        let temp = tempfile::tempdir().unwrap();
        let vault = temp.path();
        let campaign = vault.join("Campaign");
        let note = campaign.join("World/Places/Ford.md");
        let beside = campaign.join("World/Places");
        assert_eq!(folder_for(&campaign, &note), beside);
        app_json(&campaign, Some("Attachments"));
        assert_eq!(folder_for(&campaign, &note), campaign.join("Attachments"));
        app_json(&campaign, Some("./"));
        assert_eq!(folder_for(&campaign, &note), beside);
        app_json(&campaign, Some("./images"));
        assert_eq!(folder_for(&campaign, &note), beside.join("images"));
        app_json(&campaign, None);
        assert_eq!(folder_for(&campaign, &note), campaign);
        app_json(&campaign, Some("../Elsewhere"));
        assert_eq!(folder_for(&campaign, &note), beside);
        assert_eq!(vault_attachments(&campaign), None);
        fs::remove_dir_all(campaign.join(".obsidian")).unwrap();
        app_json(vault, None);
        assert_eq!(
            folder_for(&campaign, &note),
            beside,
            "the vault’s own folder"
        );
        assert_eq!(vault_attachments(&campaign), Some(vault.to_path_buf()));
        app_json(vault, Some("Campaign/Art"));
        assert_eq!(folder_for(&campaign, &note), campaign.join("Art"));
        assert_eq!(vault_attachments(&campaign), None);
        let made = save(&campaign, &campaign.join("Art"), "map", "png", PNG).unwrap();
        assert_eq!(made.embed, "![[/Campaign/Art/map.png]]");
        assert!(embed_for(&campaign, &vault.join("Art/map.png")).is_err());
        app_json(vault, Some("Shared"));
        assert_eq!(folder_for(&campaign, &note), beside);
        assert_eq!(vault_attachments(&campaign), Some(vault.join("Shared")));
        fs::create_dir_all(vault.join("Shared")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(vault.join("Shared"), campaign.join("Linked")).unwrap();
            app_json(vault, Some("Campaign/Linked"));
            assert_eq!(
                folder_for(&campaign, &note),
                beside,
                "a folder link is not scanned"
            );
            app_json(vault, Some("Campaign/Linked/Maps"));
            assert_eq!(folder_for(&campaign, &note), beside);
        }
        app_json(vault, Some("Campaign/.hidden"));
        assert_eq!(folder_for(&campaign, &note), beside, "a hidden folder");
        app_json(vault, Some("Campaign/Art/New"));
        assert_eq!(
            folder_for(&campaign, &note),
            campaign.join("Art/New"),
            "a folder not made yet is scanned once made"
        );
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nours";

    #[test]
    fn a_saved_image_has_a_free_name_and_its_undo_keeps_a_changed_file() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = temp.path();
        let folder = campaign.join("Art");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("map.png"), b"theirs").unwrap();
        // A sync can take the chosen name while the note waits to accept the copy.
        let mut taken = HashSet::new();
        let pending = prepare(campaign, &folder, "chart", "png", PNG, &mut taken).unwrap();
        let next = prepare(campaign, &folder, "chart", "png", PNG, &mut taken).unwrap();
        let chart = folder.join("chart.png");
        assert!(!chart.exists());
        fs::write(&chart, b"new map").unwrap();
        assert_eq!(
            pending.publish().unwrap_err(),
            "chart.png already exists. Add the image again so Splat can choose a free name."
        );
        assert_eq!(fs::read(&chart).unwrap(), b"new map");
        assert_eq!(next.publish().unwrap().name, "chart 1.png");
        let made = save(campaign, &folder, "map", "png", PNG).unwrap();
        assert_eq!(made.name, "map 1.png");
        assert_eq!(made.embed, "![[Art/map 1.png]]");
        assert_eq!(fs::read(folder.join("map.png")).unwrap(), b"theirs");
        assert_eq!(fs::read(&made.path).unwrap(), PNG);
        let changes: [(&[u8], &[u8]); 2] = [(b"words\n", b"other\n"), (PNG, b"")];
        for (bytes, edited) in changes {
            let saved = save(campaign, &folder, "words", "png", bytes).unwrap();
            fs::write(&saved.path, edited).unwrap();
            let why = format!(
                "{} changed on disk. No outside edit was replaced.",
                saved.name
            );
            assert_eq!(
                unmake(&saved),
                Err(super::super::UnmakeError::Ended(why)),
                "{edited:?}"
            );
            assert_eq!(fs::read(&saved.path).unwrap(), edited);
        }
        batch::fail_read(Some(&made.path));
        let blocked = unmake(&made);
        batch::fail_read(None);
        assert!(
            matches!(blocked, Err(super::super::UnmakeError::Retry(reason)) if reason.contains("no permission to read map 1.png")),
            "An unreadable image keeps Undo for another press"
        );
        assert_eq!(unmake(&made), Ok(()));
        assert!(!made.path.exists());
        assert!(
            matches!(unmake(&made), Err(super::super::UnmakeError::Ended(reason)) if reason.contains("map 1.png")),
            "Image Undo ends and names a missing file"
        );
        let root = save(campaign, campaign, "Ford|night #2", "png", PNG).unwrap();
        assert_eq!(root.embed, "![[Ford-night -2.png]]");
    }

    #[test]
    fn an_image_is_what_its_bytes_say_and_its_embed_names_it() {
        let gif = b"GIF89a....";
        assert_eq!(pasted(PNG), Ok("png"));
        assert_eq!(pasted(b"\xff\xd8\xff\xe0"), Ok("jpg"));
        assert_eq!(pasted(b"RIFF\0\0\0\0WEBPVP8 "), Ok("webp"));
        assert_eq!(
            pasted(gif),
            Err(
                "Splat shows PNG, JPEG and WebP images. This is a GIF image, so nothing was \
                 added."
                    .to_owned()
            )
        );
        assert_eq!(
            pasted(b"<svg"),
            Err(
                "Splat shows PNG, JPEG and WebP images. This is not one of them, so nothing \
                 was added."
                    .to_owned()
            )
        );
        assert_eq!(dropped("map.PNG", PNG), Ok(()));
        assert_eq!(dropped("map.jpeg", b"\xff\xd8\xff\xe0"), Ok(()));
        assert_eq!(
            dropped("map.png", gif),
            Err(
                "Splat shows PNG, JPEG and WebP images. “map.png” is a GIF image, so nothing \
                 was added."
                    .to_owned()
            )
        );
        assert_eq!(
            dropped("map.jpg", PNG),
            Err(
                "“map.jpg” is a PNG image, but its name does not end in .png, so nothing was \
                 added. Rename it, then try again."
                    .to_owned()
            )
        );
        let campaign = Path::new("/c");
        assert_eq!(
            embed_for(campaign, Path::new("/c/Art/map.png")).as_deref(),
            Ok("![[Art/map.png]]")
        );
        assert_eq!(
            embed_for(campaign, Path::new("/c/map.png")).as_deref(),
            Ok("![[map.png]]")
        );
        assert_eq!(
            embed_for(campaign, Path::new("/c/Art/Ford|night.png")),
            Err(
                "“Art/Ford|night.png” has a “|” in its path, and a link ends there, so nothing \
                 was added. Rename it, then try again."
                    .to_owned()
            )
        );
        assert!(embed_for(campaign, Path::new("/c/Clues #1/map.png")).is_err());
        assert!(embed_for(campaign, Path::new("/elsewhere/map.png")).is_err());
    }
}
