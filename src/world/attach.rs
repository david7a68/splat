//! Images the DM pastes or drops into a note: where a new one goes, its free name, its whole
//! write, and the check its Undo makes before it removes the file. Splat reads Obsidian's own
//! setting for the place (`attachmentFolderPath` in the vault's `.obsidian/app.json`), so an
//! image lands where Obsidian would put it, as long as Splat can show it there: a place outside
//! the campaign (and outside the note's own folder) is never used, as Splat reads only images in
//! the campaign. Nothing here runs on a frame: each call is one act of the DM's.
use super::file_fault::FileFault;
use splat::content::art::FORMATS;
use splat_campaign::file_batch as batch;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The vault that holds the campaign: the campaign's folder or the nearest folder above it with
/// Obsidian's settings (`.obsidian`).
fn vault_of(campaign_root: &Path) -> Option<&Path> {
    campaign_root
        .ancestors()
        .find(|folder| folder.join(".obsidian").is_dir())
}

/// In a larger vault a leading slash makes the link exact, even if another campaign has
/// the same folders. Keep ordinary campaign-relative links when the campaign is the vault.
pub(super) fn vault_prefix(campaign: &Path) -> Option<String> {
    let vault = vault_of(campaign)?;
    let inside = campaign.strip_prefix(vault).ok()?;
    (!inside.as_os_str().is_empty())
        .then(|| format!("/{}/", inside.to_string_lossy().replace('\\', "/")))
}

/// Where Obsidian puts a new attachment, as its setting says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Setting {
    /// No folder named (the setting is unset, unreadable, or `/`): the vault's own folder.
    VaultRoot,
    /// `./` or `./Folder`: the note's folder, or a folder under it.
    BesideNote(PathBuf),
    /// `Folder/Sub`: one folder of the vault.
    Folder(PathBuf),
}

/// The vault's attachment setting (`attachmentFolderPath`), read now.
fn setting(vault: &Path) -> Setting {
    // Obsidian's settings: Splat reads them and never writes them.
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

/// Whether `relative` stays under the folder it is joined to: no `..`, no root, no prefix.
fn stays_under(relative: &Path) -> bool {
    relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
}

/// The folder a new image for the note at `note` (its file) goes in: Obsidian's attachment
/// folder for the campaign's vault when the scan reads images there (`super::scan_reaches`:
/// in the campaign, not hidden, no folder link on the way), else the note's own folder. So
/// the place an image goes and the places Splat reads images from cannot drift apart.
pub fn folder_for(campaign_root: &Path, note: &Path) -> PathBuf {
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
    if super::scan_reaches(campaign_root, &wanted) {
        wanted
    } else {
        beside
    }
}

/// The one folder outside the campaign where the vault keeps its attachments, when there is one:
/// the campaign is a folder inside a vault, and Obsidian's setting names the vault's folder or
/// one of its folders that is not in the campaign. An image there does not show in Splat
/// (`Images::outside`).
pub fn vault_attachments(campaign_root: &Path) -> Option<PathBuf> {
    let vault = vault_of(campaign_root)?;
    let folder = match setting(vault) {
        Setting::VaultRoot => vault.to_path_buf(),
        Setting::Folder(folder) if stays_under(&folder) => vault.join(folder),
        Setting::BesideNote(_) | Setting::Folder(_) => return None,
    };
    (!folder.starts_with(campaign_root)).then_some(folder)
}

/// The extension Splat reads as an image of a kind it shows, in lower case (`FORMATS`): the
/// test the scan makes of a file's name.
pub fn shown_extension(extension: &str) -> Option<String> {
    let extension = extension.to_lowercase();
    FORMATS.contains(&extension.as_str()).then_some(extension)
}

/// What an image file is, by its first bytes (never by its name): the kinds Splat shows, and
/// the common kinds it does not, so a refusal can name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Tiff,
}

/// How many first bytes `Format::of` reads.
pub const HEAD: usize = 12;

impl Format {
    /// The kind of image `bytes` start with, when they start like one.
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

    /// The kind in words (`a GIF image`).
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

    /// The extension Splat writes for this kind, when Splat shows it.
    pub fn shown(self) -> Option<&'static str> {
        match self {
            Self::Png => Some("png"),
            Self::Jpeg => Some("jpg"),
            Self::Webp => Some("webp"),
            Self::Gif | Self::Bmp | Self::Tiff => None,
        }
    }

    /// Whether a file name's extension (in any case) names this kind.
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

/// The words for an image Splat does not show: `subject` (`This`, `“map.png”`) is `format`, or
/// no image kind Splat knows.
fn not_shown(subject: &str, format: Option<Format>) -> String {
    format!(
        "{SHOWN_FORMATS} {subject} is {}, so nothing was added.",
        format.map_or("not one of them", Format::words)
    )
}

/// The extension a pasted image is saved with, from its bytes; else why nothing was added.
pub fn pasted(bytes: &[u8]) -> Result<&'static str, String> {
    let format = Format::of(bytes);
    format
        .and_then(Format::shown)
        .ok_or_else(|| not_shown("This", format))
}

/// Whether a dropped file named `name`, whose first bytes are `head` (`HEAD` of them), is an
/// image Splat shows, and its name says the kind it is; else why nothing was added.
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

/// The characters that end or cut a `[[link]]`'s target: a name that holds one cannot be
/// embedded as it is.
const LINK_MARKS: [char; 5] = ['|', '#', '^', '[', ']'];

/// The embed that names exactly the file at `file` (`![[Art/map.png]]`), qualified from the
/// vault root in a nested campaign. The reader finds it before any other image (`Images::find`), whatever
/// the index knows of other images. The one maker of an image embed: it gives one only when the
/// reader's own parse (`first_image`) reads it back as an embed of that path; else why not.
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

/// An image file Splat saved, as it saved it: what its Undo checks before it removes the file.
/// Only `save` makes one, from the bytes it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeImage {
    /// The file's name (`Pasted image 20261206153000.png`).
    pub name: String,
    pub path: PathBuf,
    /// The embed that names it (`embed_for`).
    pub embed: String,
    print: batch::BytesPrint,
}

/// A new image file holding `bytes` in `folder` of the campaign at `campaign_root`, named
/// `stem.extension`, or `stem 1.extension` and on while a file of the folder has that name. A
/// mark that cuts a link (`LINK_MARKS`) becomes `-` in the name Splat chooses. Nothing is
/// written when no embed names the file exactly (`embed_for`). Written whole: a temporary file,
/// then a rename that never replaces a file.
pub fn save(
    campaign_root: &Path,
    folder: &Path,
    stem: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<MadeImage, String> {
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
        let embed = embed_for(campaign_root, &path)?;
        match batch::create(&path, bytes) {
            Ok(()) => {
                return Ok(MadeImage {
                    name,
                    path,
                    embed,
                    print: batch::BytesPrint::of(bytes),
                });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(failed(&path, &error)),
        }
    }
    Err(format!(
        "Splat found no free name for “{stem}.{extension}” in {}.",
        folder.display()
    ))
}

/// Compare the save receipt with the file without consuming Undo in a test.
#[cfg(test)]
fn unchanged(made: &MadeImage) -> Result<(), String> {
    match std::fs::read(&made.path) {
        Ok(bytes) if batch::BytesPrint::of(&bytes) == made.print => Ok(()),
        Ok(_) => {
            Err(batch::Refusal::Changed.explain(&made.path, batch::Action::RemoveImage(&made.name)))
        }
        Err(error) => Err(batch::Refusal::Unreadable(error).words(&made.path)),
    }
}

/// Undo of a saved image (or the take-back of one whose embed did not go in): the file goes only
/// while it holds exactly the bytes Splat wrote; else it stays, and the reason says why.
pub fn unmake(made: &MadeImage) -> Result<Option<String>, super::UnmakeError> {
    super::removed_creation(
        &made.path,
        batch::remove_seen_bytes(&made.path, &made.print),
        batch::Action::RemoveImage(&made.name),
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

    fn app_json(vault: &Path, folder: Option<&str>) {
        fs::create_dir_all(vault.join(".obsidian")).unwrap();
        let text = match folder {
            Some(folder) => format!("{{\"attachmentFolderPath\": \"{folder}\"}}"),
            None => "{}".to_owned(),
        };
        fs::write(vault.join(".obsidian/app.json"), text).unwrap();
    }

    /// Obsidian's setting picks the folder while Splat can show an image there; a place outside
    /// the campaign, or a setting that leaves the vault, gives the note's own folder.
    #[test]
    fn an_image_goes_where_obsidian_puts_it_while_splat_can_show_it() {
        let temp = tempfile::tempdir().unwrap();
        let vault = temp.path();
        let campaign = vault.join("Campaign");
        let note = campaign.join("World/Places/Ford.md");
        let beside = campaign.join("World/Places");
        // No vault: beside the note.
        assert_eq!(folder_for(&campaign, &note), beside);
        // The campaign is the vault.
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
        // The campaign is a folder of a larger vault.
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
        assert_eq!(embed_for(&campaign, &made.path).unwrap(), made.embed);
        assert!(embed_for(&campaign, &vault.join("Art/map.png")).is_err());
        app_json(vault, Some("Shared"));
        assert_eq!(folder_for(&campaign, &note), beside);
        assert_eq!(vault_attachments(&campaign), Some(vault.join("Shared")));
        // A folder the scan does not read is no place for an image: a link to a shared folder,
        // a hidden folder.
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

    /// A save takes a name no file of the folder has, and its embed names that file by its
    /// path; its Undo removes the file only while it holds exactly the saved bytes: a
    /// byte-order mark or a line ending added is a change.
    #[test]
    fn a_saved_image_has_a_free_name_and_its_undo_keeps_a_changed_file() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = temp.path();
        let folder = campaign.join("Art");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("map.png"), b"theirs").unwrap();
        let made = save(campaign, &folder, "map", "png", PNG).unwrap();
        assert_eq!(made.name, "map 1.png");
        assert_eq!(made.embed, "![[Art/map 1.png]]");
        assert_eq!(fs::read(folder.join("map.png")).unwrap(), b"theirs");
        assert_eq!(fs::read(&made.path).unwrap(), PNG);
        assert_eq!(unchanged(&made), Ok(()));
        // An outside change: the Undo keeps the file and says why.
        let kept = "“map 1.png” changed or moved since Splat saved it, so it stays.";
        let same_words: [(&[u8], &[u8]); 2] = [
            (b"words\n", b"\xef\xbb\xbfwords\n"),
            (b"line\nline\n", b"line\r\nline\r\n"),
        ];
        for (bytes, edited) in same_words {
            let saved = save(campaign, &folder, "words", "png", bytes).unwrap();
            fs::write(&saved.path, edited).unwrap();
            let why = format!(
                "“{}” changed or moved since Splat saved it, so it stays.",
                saved.name
            );
            assert_eq!(unchanged(&saved), Err(why.clone()), "{edited:?}");
            assert_eq!(
                unmake(&saved),
                Err(super::super::UnmakeError::Ended(why)),
                "{edited:?}"
            );
            assert_eq!(fs::read(&saved.path).unwrap(), edited);
        }
        fs::write(&made.path, b"edited").unwrap();
        assert_eq!(
            unmake(&made),
            Err(super::super::UnmakeError::Ended(kept.to_owned()))
        );
        fs::write(&made.path, PNG).unwrap();
        batch::fail_read(Some(&made.path));
        let blocked = unmake(&made);
        batch::fail_read(None);
        assert!(
            matches!(blocked, Err(super::super::UnmakeError::Retry(reason)) if reason.contains("no permission to read map 1.png")),
            "An unreadable image keeps Undo for another press"
        );
        assert_eq!(unmake(&made), Ok(None));
        assert!(!made.path.exists());
        let missing = |reason: &str| reason.starts_with("Splat cannot find map 1.png.");
        assert!(
            unchanged(&made).is_err_and(|reason| missing(&reason)),
            "The image check names a missing file"
        );
        assert!(
            matches!(unmake(&made), Err(super::super::UnmakeError::Ended(reason)) if missing(&reason)),
            "Image Undo ends and names a missing file"
        );
        // At the campaign's root the path is the name; a mark that cuts a link is not kept.
        let root = save(campaign, campaign, "Ford|night #2", "png", PNG).unwrap();
        assert_eq!(root.embed, "![[Ford-night -2.png]]");
    }

    /// An image's kind comes from its bytes, never its name: a kind Splat does not show, or a
    /// name that says another kind, is refused with the true reason. An embed names exactly
    /// its file, or there is none.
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
